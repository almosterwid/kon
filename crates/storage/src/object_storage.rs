use std::time::Duration;

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use hmac::{Hmac, Mac};
use neurovault_core::{config::AppConfig, AppError, AppResult};
use reqwest::Client;
use sha2::{Digest, Sha256};
use url::Url;

type HmacSha256 = Hmac<Sha256>;

const EMPTY_PAYLOAD_SHA256: &str =
    "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";

/// Vendor-neutral S3-compatible object storage trait.
/// Works with Backblaze B2, Cloudflare R2, Storj, Tigris, Oracle OCI, MinIO, and AWS S3.
#[async_trait]
pub trait ObjectStorage: Send + Sync {
    async fn put_object(&self, key: &str, content_type: &str, bytes: &[u8]) -> AppResult<()>;
    async fn delete_object(&self, key: &str) -> AppResult<()>;
    fn presign_get_url(
        &self,
        key: &str,
        download_filename: Option<&str>,
        expires_secs: u64,
    ) -> AppResult<String>;
    fn provider_label(&self) -> &str;
}

/// Pure-Rust AWS Signature Version 4 S3 client using path-style URLs.
#[derive(Clone)]
pub struct S3ObjectStorage {
    client: Client,
    endpoint: String,
    host: String,
    bucket: String,
    region: String,
    access_key_id: String,
    secret_access_key: String,
    provider_label: String,
}

impl S3ObjectStorage {
    /// Builds an S3 client from `AppConfig` when `S3_ENDPOINT`, `S3_BUCKET`,
    /// `S3_ACCESS_KEY_ID`, and `S3_SECRET_ACCESS_KEY` are all set.
    pub fn from_config(cfg: &AppConfig) -> AppResult<Option<Self>> {
        let client = Client::builder()
            .timeout(Duration::from_secs(60))
            .build()
            .map_err(|e| AppError::internal(format!("Failed to build S3 HTTP client: {e}")))?;
        Self::from_config_with_client(cfg, client)
    }

    pub fn from_config_with_client(cfg: &AppConfig, client: Client) -> AppResult<Option<Self>> {
        if !cfg.s3_configured() {
            return Ok(None);
        }
        let bucket = cfg.s3_bucket.clone().unwrap_or_default();
        let access_key_id = cfg.s3_access_key_id.clone().unwrap_or_default();
        let secret_access_key = cfg.s3_secret_access_key.clone().unwrap_or_default();
        let storage = Self::with_client(
            client,
            cfg.s3_endpoint.clone(),
            bucket,
            cfg.s3_region.clone(),
            access_key_id,
            secret_access_key,
            cfg.s3_provider_label(),
        )?;
        Ok(Some(storage))
    }

    pub fn new(
        endpoint: String,
        bucket: String,
        region: String,
        access_key_id: String,
        secret_access_key: String,
        provider_label: String,
    ) -> AppResult<Self> {
        let client = Client::builder()
            .timeout(Duration::from_secs(60))
            .build()
            .map_err(|e| AppError::internal(format!("Failed to build S3 HTTP client: {e}")))?;
        Self::with_client(
            client,
            endpoint,
            bucket,
            region,
            access_key_id,
            secret_access_key,
            provider_label,
        )
    }

    pub fn with_client(
        client: Client,
        endpoint: String,
        bucket: String,
        region: String,
        access_key_id: String,
        secret_access_key: String,
        provider_label: String,
    ) -> AppResult<Self> {
        let trimmed_endpoint = endpoint.trim().trim_end_matches('/').to_string();
        let parsed = Url::parse(&trimmed_endpoint)
            .map_err(|e| AppError::validation(format!("Invalid S3_ENDPOINT URL: {e}")))?;
        let host = host_header_for_url(&parsed)?;

        Ok(Self {
            client,
            endpoint: trimmed_endpoint,
            host,
            bucket: bucket.trim().to_string(),
            region: region.trim().to_string(),
            access_key_id: access_key_id.trim().to_string(),
            secret_access_key: secret_access_key.trim().to_string(),
            provider_label,
        })
    }

    fn canonical_uri(&self, key: &str) -> String {
        let mut out = String::from("/");
        out.push_str(&uri_encode(&self.bucket));
        for segment in key.trim_start_matches('/').split('/') {
            out.push('/');
            out.push_str(&uri_encode(segment));
        }
        out
    }

    fn object_url(&self, key: &str) -> String {
        format!("{}{}", self.endpoint, self.canonical_uri(key))
    }

    fn authorization_header(
        &self,
        method: &str,
        canonical_uri: &str,
        canonical_query: &str,
        signed_headers: &[(&str, &str)],
        payload_hash: &str,
        now: DateTime<Utc>,
    ) -> AppResult<(String, String)> {
        let amz_date = now.format("%Y%m%dT%H%M%SZ").to_string();
        let date_stamp = now.format("%Y%m%d").to_string();

        let mut headers = signed_headers.to_vec();
        headers.sort_by(|a, b| a.0.cmp(b.0));

        let mut canonical_headers = String::new();
        let mut signed_names = Vec::with_capacity(headers.len());
        for (name, value) in &headers {
            canonical_headers.push_str(name);
            canonical_headers.push(':');
            canonical_headers.push_str(value.trim());
            canonical_headers.push('\n');
            signed_names.push(*name);
        }
        let signed_headers_str = signed_names.join(";");

        let canonical_request = format!(
            "{method}\n{canonical_uri}\n{canonical_query}\n{canonical_headers}\n{signed_headers_str}\n{payload_hash}"
        );
        let canonical_hash = sha256_hex(canonical_request.as_bytes());
        let credential_scope = format!("{date_stamp}/{}/s3/aws4_request", self.region);
        let string_to_sign =
            format!("AWS4-HMAC-SHA256\n{amz_date}\n{credential_scope}\n{canonical_hash}");

        let signing_key = derive_signing_key(&self.secret_access_key, &date_stamp, &self.region)?;
        let signature = hex::encode(hmac_sha256(&signing_key, string_to_sign.as_bytes())?);

        let auth = format!(
            "AWS4-HMAC-SHA256 Credential={}/{credential_scope}, SignedHeaders={signed_headers_str}, Signature={signature}",
            self.access_key_id
        );
        Ok((amz_date, auth))
    }

    fn presign_get_at(
        &self,
        key: &str,
        download_filename: Option<&str>,
        expires_secs: u64,
        now: DateTime<Utc>,
    ) -> AppResult<String> {
        let expires = expires_secs.clamp(60, 604_800);
        let amz_date = now.format("%Y%m%dT%H%M%SZ").to_string();
        let date_stamp = now.format("%Y%m%d").to_string();
        let credential_scope = format!("{date_stamp}/{}/s3/aws4_request", self.region);
        let credential = format!("{}/{credential_scope}", self.access_key_id);

        let mut query_params: Vec<(String, String)> = vec![
            (
                "X-Amz-Algorithm".to_string(),
                "AWS4-HMAC-SHA256".to_string(),
            ),
            ("X-Amz-Credential".to_string(), credential),
            ("X-Amz-Date".to_string(), amz_date.clone()),
            ("X-Amz-Expires".to_string(), expires.to_string()),
            ("X-Amz-SignedHeaders".to_string(), "host".to_string()),
        ];

        if let Some(filename) = download_filename {
            let safe_name = sanitize_download_filename(filename);
            query_params.push((
                "response-content-disposition".to_string(),
                format!("attachment; filename=\"{safe_name}\""),
            ));
        }

        let canonical_query = build_canonical_query(&query_params);
        let canonical_uri = self.canonical_uri(key);
        let canonical_headers = format!("host:{}\n", self.host);
        let canonical_request = format!(
            "GET\n{canonical_uri}\n{canonical_query}\n{canonical_headers}\nhost\nUNSIGNED-PAYLOAD"
        );

        let canonical_hash = sha256_hex(canonical_request.as_bytes());
        let string_to_sign =
            format!("AWS4-HMAC-SHA256\n{amz_date}\n{credential_scope}\n{canonical_hash}");
        let signing_key = derive_signing_key(&self.secret_access_key, &date_stamp, &self.region)?;
        let signature = hex::encode(hmac_sha256(&signing_key, string_to_sign.as_bytes())?);

        Ok(format!(
            "{}{canonical_uri}?{canonical_query}&X-Amz-Signature={signature}",
            self.endpoint
        ))
    }
}

#[async_trait]
impl ObjectStorage for S3ObjectStorage {
    async fn put_object(&self, key: &str, content_type: &str, bytes: &[u8]) -> AppResult<()> {
        let now = Utc::now();
        let payload_hash = sha256_hex(bytes);
        let amz_date = now.format("%Y%m%dT%H%M%SZ").to_string();
        let canonical_uri = self.canonical_uri(key);

        let signed_headers = [
            ("content-type", content_type),
            ("host", self.host.as_str()),
            ("x-amz-content-sha256", payload_hash.as_str()),
            ("x-amz-date", amz_date.as_str()),
        ];
        let (date_hdr, auth_hdr) = self.authorization_header(
            "PUT",
            &canonical_uri,
            "",
            &signed_headers,
            &payload_hash,
            now,
        )?;

        let url = self.object_url(key);
        let resp = self
            .client
            .put(&url)
            .header("content-type", content_type)
            .header("x-amz-content-sha256", &payload_hash)
            .header("x-amz-date", &date_hdr)
            .header("authorization", &auth_hdr)
            .body(bytes.to_vec())
            .send()
            .await
            .map_err(|e| AppError::external(format!("S3 PUT request failed: {e}")))?;

        if !resp.status().is_success() {
            let status = resp.status();
            let body = resp.text().await.unwrap_or_default();
            return Err(AppError::external(format!(
                "S3 PUT failed with HTTP {status}: {body}"
            )));
        }
        Ok(())
    }

    async fn delete_object(&self, key: &str) -> AppResult<()> {
        let now = Utc::now();
        let amz_date = now.format("%Y%m%dT%H%M%SZ").to_string();
        let canonical_uri = self.canonical_uri(key);

        let signed_headers = [
            ("host", self.host.as_str()),
            ("x-amz-content-sha256", EMPTY_PAYLOAD_SHA256),
            ("x-amz-date", amz_date.as_str()),
        ];
        let (date_hdr, auth_hdr) = self.authorization_header(
            "DELETE",
            &canonical_uri,
            "",
            &signed_headers,
            EMPTY_PAYLOAD_SHA256,
            now,
        )?;

        let url = self.object_url(key);
        let resp = self
            .client
            .delete(&url)
            .header("x-amz-content-sha256", EMPTY_PAYLOAD_SHA256)
            .header("x-amz-date", &date_hdr)
            .header("authorization", &auth_hdr)
            .send()
            .await
            .map_err(|e| AppError::external(format!("S3 DELETE request failed: {e}")))?;

        let status = resp.status();
        if status.is_success() || status.as_u16() == 404 {
            return Ok(());
        }
        let body = resp.text().await.unwrap_or_default();
        Err(AppError::external(format!(
            "S3 DELETE failed with HTTP {status}: {body}"
        )))
    }

    fn presign_get_url(
        &self,
        key: &str,
        download_filename: Option<&str>,
        expires_secs: u64,
    ) -> AppResult<String> {
        self.presign_get_at(key, download_filename, expires_secs, Utc::now())
    }

    fn provider_label(&self) -> &str {
        &self.provider_label
    }
}

fn host_header_for_url(parsed: &Url) -> AppResult<String> {
    let host = parsed
        .host_str()
        .ok_or_else(|| AppError::validation("S3_ENDPOINT is missing a hostname"))?;
    match (parsed.scheme(), parsed.port()) {
        ("https", Some(443)) | ("http", Some(80)) | (_, None) => Ok(host.to_string()),
        (_, Some(port)) => Ok(format!("{host}:{port}")),
    }
}

fn build_canonical_query(params: &[(String, String)]) -> String {
    let mut encoded: Vec<(String, String)> = params
        .iter()
        .map(|(k, v)| (uri_encode(k), uri_encode(v)))
        .collect();
    encoded.sort();
    encoded
        .into_iter()
        .map(|(k, v)| format!("{k}={v}"))
        .collect::<Vec<_>>()
        .join("&")
}

/// RFC 3986 percent-encoding required by AWS Signature V4.
fn uri_encode(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for byte in input.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

fn sanitize_download_filename(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | ' ') {
                c
            } else {
                '_'
            }
        })
        .collect();
    let trimmed = cleaned.trim();
    if trimmed.is_empty() {
        "attachment.bin".to_string()
    } else {
        trimmed.to_string()
    }
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    hex::encode(hasher.finalize())
}

fn hmac_sha256(key: &[u8], data: &[u8]) -> AppResult<Vec<u8>> {
    let mut mac = HmacSha256::new_from_slice(key)
        .map_err(|e| AppError::Crypto(format!("HMAC key initialization failed: {e}")))?;
    mac.update(data);
    Ok(mac.finalize().into_bytes().to_vec())
}

fn derive_signing_key(secret: &str, date_stamp: &str, region: &str) -> AppResult<Vec<u8>> {
    let k_secret = format!("AWS4{secret}");
    let k_date = hmac_sha256(k_secret.as_bytes(), date_stamp.as_bytes())?;
    let k_region = hmac_sha256(&k_date, region.as_bytes())?;
    let k_service = hmac_sha256(&k_region, b"s3")?;
    hmac_sha256(&k_service, b"aws4_request")
}

#[cfg(test)]
mod tests {
    use chrono::TimeZone;
    use neurovault_core::config::infer_s3_region;

    use super::*;

    #[test]
    fn infer_region_detects_backblaze_b2_and_r2() {
        assert_eq!(
            infer_s3_region("https://s3.us-west-004.backblazeb2.com"),
            Some("us-west-004".to_string())
        );
        assert_eq!(
            infer_s3_region("https://s3.eu-central-003.backblazeb2.com/"),
            Some("eu-central-003".to_string())
        );
        assert_eq!(
            infer_s3_region("https://abc123.r2.cloudflarestorage.com"),
            Some("auto".to_string())
        );
        assert_eq!(infer_s3_region("https://gateway.storjshare.io"), None);
    }

    #[test]
    fn presigned_get_url_is_deterministic_and_well_formed() {
        let s3 = S3ObjectStorage::new(
            "https://s3.us-west-004.backblazeb2.com".to_string(),
            "kon-vault-files".to_string(),
            "us-west-004".to_string(),
            "004testkeyid".to_string(),
            "K004testsecretvalue".to_string(),
            "Backblaze B2".to_string(),
        )
        .expect("valid s3 config");

        let fixed_time = Utc
            .with_ymd_and_hms(2026, 12, 18, 12, 0, 0)
            .single()
            .expect("valid timestamp");
        let url_a = s3
            .presign_get_at(
                "blobs/abcdef0123456789",
                Some("Research Paper (2026).pdf"),
                300,
                fixed_time,
            )
            .expect("presigned url");
        let url_b = s3
            .presign_get_at(
                "blobs/abcdef0123456789",
                Some("Research Paper (2026).pdf"),
                300,
                fixed_time,
            )
            .expect("presigned url repeat");

        assert_eq!(url_a, url_b);
        assert!(url_a.starts_with(
            "https://s3.us-west-004.backblazeb2.com/kon-vault-files/blobs/abcdef0123456789?"
        ));
        assert!(url_a.contains("X-Amz-Algorithm=AWS4-HMAC-SHA256"));
        assert!(url_a.contains(
            "X-Amz-Credential=004testkeyid%2F20261218%2Fus-west-004%2Fs3%2Faws4_request"
        ));
        assert!(url_a.contains("X-Amz-Expires=300"));
        assert!(url_a.contains("X-Amz-SignedHeaders=host"));
        assert!(url_a.contains("response-content-disposition="));
        assert!(url_a.contains("&X-Amz-Signature="));
    }
}
