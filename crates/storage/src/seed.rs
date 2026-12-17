use argon2::{
    password_hash::{rand_core::OsRng, PasswordHasher, SaltString},
    Argon2,
};
use chrono::{Duration, Utc};
use neurovault_core::{AppError, AppResult, EvidenceCitation};
use tracing::info;
use uuid::Uuid;

use crate::{db_query_execute, db_query_scalar, DbPool};

pub const DEMO_USER_ID: Uuid = Uuid::from_u128(0x0192_0000_0000_7000_8000_0000_0000_0001);
pub const DEMO_USER_EMAIL: &str = "researcher@neurovault.app";

struct SeedNote {
    id: Uuid,
    title: &'static str,
    source_kind: &'static str,
    source_url: Option<&'static str>,
    source_label: &'static str,
    tags: &'static [&'static str],
    status: &'static str,
    summary: &'static str,
    content: &'static str,
}

pub async fn seed_demo_vault_if_empty(pool: &DbPool) -> AppResult<()> {
    let existing: i64 = db_query_scalar!(
        pool,
        "SELECT COUNT(*) FROM users WHERE id = $1",
        DEMO_USER_ID.to_string()
    )
    .map_err(|e| AppError::storage(format!("Failed checking seed state: {e}")))?;

    if existing > 0 {
        return Ok(());
    }

    info!("Seeding NeuroVault demo research vault");
    let now = Utc::now();
    let salt = SaltString::generate(&mut OsRng);
    let password_hash = Argon2::default()
        .hash_password(b"neurovault-demo", &salt)
        .map_err(|e| AppError::internal(format!("Failed hashing demo password: {e}")))?
        .to_string();

    db_query_execute!(
        pool,
        "INSERT INTO users (id, email, display_name, password_hash, theme, reduced_motion, created_at, updated_at) VALUES ($1, $2, $3, $4, $5, $6, $7, $8)",
        DEMO_USER_ID.to_string(),
        DEMO_USER_EMAIL,
        "Dr. Elena Vance",
        password_hash,
        "midnight",
        0_i64,
        (now - Duration::days(24)).to_rfc3339(),
        now.to_rfc3339(),
    )
    .map_err(|e| AppError::storage(e.to_string()))?;

    let n_sleep = Uuid::from_u128(0x0192_0001_0000_7000_8000_0000_0000_0001);
    let n_spaced = Uuid::from_u128(0x0192_0001_0000_7000_8000_0000_0000_0002);
    let n_raft = Uuid::from_u128(0x0192_0001_0000_7000_8000_0000_0000_0003);
    let n_crdt = Uuid::from_u128(0x0192_0001_0000_7000_8000_0000_0000_0004);
    let n_argon2 = Uuid::from_u128(0x0192_0001_0000_7000_8000_0000_0000_0005);
    let n_sodium = Uuid::from_u128(0x0192_0001_0000_7000_8000_0000_0000_0006);
    let n_zettelkasten = Uuid::from_u128(0x0192_0001_0000_7000_8000_0000_0000_0007);
    let n_epistemics = Uuid::from_u128(0x0192_0001_0000_7000_8000_0000_0000_0008);
    let n_wasm = Uuid::from_u128(0x0192_0001_0000_7000_8000_0000_0000_0009);
    let n_barnes_hut = Uuid::from_u128(0x0192_0001_0000_7000_8000_0000_0000_0010);

    let notes = vec![
        SeedNote {
            id: n_sleep,
            title: "Hippocampal Replay & Systems Consolidation",
            source_kind: "link",
            source_url: Some("https://www.nature.com/articles/nrn2762"),
            source_label: "Nature Reviews Neuroscience",
            tags: &["neuroscience", "memory", "sleep"],
            status: "verified",
            summary: "Sharp-wave ripples during slow-wave sleep coordinate transfer of episodic traces from hippocampus to neocortex.",
            content: "# Hippocampal Replay & Systems Consolidation\n\nDuring non-REM slow-wave sleep, hippocampal sharp-wave ripples (150–250 Hz) replay compressed waking firing sequences, coupling with thalamocortical sleep spindles.\n\nThis dialogue stabilizes fragile episodic traces into distributed neocortical representations—directly explaining why [[Spaced Repetition & Retrieval Practice]] outperforms massed cramming across sleep cycles.\n\n## Key Observations\n- Disrupting sharp-wave ripples in rodent spatial tasks impairs next-day memory retention.\n- Consolidation is selective: emotionally salient or schema-consistent memories receive prioritized replay.\n- Links closely with [[Zettelkasten & Evergreen Synthesis]] when connecting new ideas to existing conceptual schemas.",
        },
        SeedNote {
            id: n_spaced,
            title: "Spaced Repetition & Retrieval Practice",
            source_kind: "note",
            source_url: None,
            source_label: "Cognitive Science Seminar",
            tags: &["neuroscience", "learning", "memory"],
            status: "verified",
            summary: "Active recall spaced near the forgetting threshold produces durable long-term retention.",
            content: "# Spaced Repetition & Retrieval Practice\n\nActive retrieval strengthens synaptic pathways far more effectively than passive rereading (the testing effect, Roediger & Karpicke 2006).\n\nModern scheduling algorithms such as FSRS model memory stability and retrievability separately, improving over static SM-2 intervals. Relies biologically on [[Hippocampal Replay & Systems Consolidation]].\n\n## Practical Synthesis\n- Atomic notes from [[Zettelkasten & Evergreen Synthesis]] double as durable prompts.\n- Interleaving related topics improves transfer and reduces illusion of competence.",
        },
        SeedNote {
            id: n_raft,
            title: "Raft Consensus & Log Replication",
            source_kind: "link",
            source_url: Some("https://raft.github.io/raft.pdf"),
            source_label: "USENIX ATC 2014",
            tags: &["distributed-systems", "consensus", "architecture"],
            status: "verified",
            summary: "Leader-based consensus protocol decomposing replicated state machines into leader election, log replication, and safety.",
            content: "# Raft Consensus & Log Replication\n\nRaft achieves strong consistency across a cluster of $2f + 1$ nodes, tolerating up to $f$ crash failures without Byzantine faults.\n\nUnlike eventual convergence approaches such as [[CRDTs & Local-First Sync]], Raft serializes every mutation through a single elected leader with monotonically increasing term numbers.\n\n## Safety Invariant\n- Election Restriction guarantees a candidate's log is at least as up-to-date as any majority quorum.\n- Once an entry from the current term is replicated to a majority, it is permanently committed.",
        },
        SeedNote {
            id: n_crdt,
            title: "CRDTs & Local-First Sync",
            source_kind: "link",
            source_url: Some("https://www.inkandswitch.com/local-first/"),
            source_label: "Ink & Switch",
            tags: &["distributed-systems", "local-first", "architecture"],
            status: "disputed",
            summary: "Conflict-free replicated data types enable offline editing with mathematical convergence, though metadata overhead remains nontrivial.",
            content: "# CRDTs & Local-First Sync\n\nState-based and operation-based CRDTs allow replicas to diverge offline and merge deterministically without coordination.\n\nContrast with [[Raft Consensus & Log Replication]], which blocks writes during network partitions lacking a quorum.\n\n## Claims to Check\n- CRDTs completely eliminate the need for any central server or garbage collection of tombstones.\n- Rich text collaborative editors using RGA or Fugue scale to hundreds of thousands of edits with low memory overhead when compacted.",
        },
        SeedNote {
            id: n_argon2,
            title: "Argon2id Password Hashing & Memory Hardness",
            source_kind: "link",
            source_url: Some("https://datatracker.ietf.org/doc/html/rfc9106"),
            source_label: "IETF RFC 9106",
            tags: &["cryptography", "security", "rust"],
            status: "verified",
            summary: "RFC 9106 recommends Argon2id for password hashing to resist both GPU cracking and side-channel timing attacks.",
            content: "# Argon2id Password Hashing & Memory Hardness\n\nArgon2id combines Argon2i (data-independent memory access in the first pass, resisting cache-timing side channels) with Argon2d (data-dependent access, maximizing resistance against TMTO and GPU/ASIC attacks).\n\nPair with authenticated encryption like ChaCha20-Poly1305 for secrets at rest, and verify claims using [[Epistemic Hygiene & Source Provenance]].\n\n## RFC 9106 Defaults\n- Minimum 19 MiB memory with 2 iterations (OWASP baseline) or 64 MiB for higher-security servers.\n- Unique 128-bit cryptographically random salt per credential.",
        },
        SeedNote {
            id: n_sodium,
            title: "Sodium-Ion Grid Storage Economics",
            source_kind: "link",
            source_url: Some("https://www.iea.org/reports/batteries-and-secure-energy-transitions"),
            source_label: "IEA Energy Brief",
            tags: &["climate", "energy", "hardware"],
            status: "disputed",
            summary: "Sodium-ion cells eliminate lithium and cobalt supply bottlenecks, trading volumetric energy density for cold-weather resilience.",
            content: "# Sodium-Ion Grid Storage Economics\n\nSodium-ion batteries replace lithium with abundant sodium carbonate and allow aluminum current collectors on both electrodes, lowering material cost exposure.\n\n## Claims to Check\n- Commercial sodium-ion cells already exceed 350 Wh/kg gravimetric energy density at the pack level.\n- Sodium-ion chemistry exhibits stronger low-temperature discharge retention than standard LFP cells below -10 °C.\n\nSee [[Epistemic Hygiene & Source Provenance]] for tracking evolving hardware benchmarks over time.",
        },
        SeedNote {
            id: n_zettelkasten,
            title: "Zettelkasten & Evergreen Synthesis",
            source_kind: "note",
            source_url: None,
            source_label: "Personal Research Notes",
            tags: &["pkm", "learning", "epistemics"],
            status: "verified",
            summary: "Atomic, densely linked notes turn passive reading highlights into a compounding network of original arguments.",
            content: "# Zettelkasten & Evergreen Synthesis\n\nNiklas Luhmann's slip-box thrived not because of rigid folder hierarchies, but because dense bidirectional links surfaced unexpected collisions across disciplines.\n\nWhen paired with [[Spaced Repetition & Retrieval Practice]] and [[Epistemic Hygiene & Source Provenance]], a knowledge graph becomes both a memory prosthesis and a live audit trail for what you actually know versus what you merely assumed.",
        },
        SeedNote {
            id: n_epistemics,
            title: "Epistemic Hygiene & Source Provenance",
            source_kind: "note",
            source_url: None,
            source_label: "Methodology Guide",
            tags: &["epistemics", "verification", "pkm"],
            status: "verified",
            summary: "Decomposing notes into atomic, timestamped claims prevents stale assumptions from silently infecting downstream conclusions.",
            content: "# Epistemic Hygiene & Source Provenance\n\nEvery note blends durable definitions with perishable empirical claims (benchmarks, market share, clinical findings). Without timestamps and primary citations, outdated assertions propagate silently across [[Zettelkasten & Evergreen Synthesis]] links.\n\n## Verification Loop\n1. Extract atomic falsifiable claims.\n2. Retrieve primary evidence rather than tertiary summaries.\n3. Record verdict, confidence, and timestamp so claims can be re-audited months later.",
        },
        SeedNote {
            id: n_wasm,
            title: "WebAssembly Canvas & Rust UI Hydration",
            source_kind: "note",
            source_url: None,
            source_label: "Systems Engineering Log",
            tags: &["rust", "wasm", "graphics"],
            status: "unchecked",
            summary: "Running spatial layout physics in Rust/WASM keeps graph interaction predictable without GC pauses.",
            content: "# WebAssembly Canvas & Rust UI Hydration\n\nServer-side rendering delivers immediate first paint while WebAssembly hydration attaches interactive signals and direct HTML5 Canvas rendering.\n\nBy compiling [[Barnes-Hut Quadtree Force Layout]] directly into WASM, thousands of nodes simulate with deterministic memory layout and zero garbage-collection jank.",
        },
        SeedNote {
            id: n_barnes_hut,
            title: "Barnes-Hut Quadtree Force Layout",
            source_kind: "link",
            source_url: Some("https://en.wikipedia.org/wiki/Barnes%E2%80%93Hut_simulation"),
            source_label: "Computational Physics",
            tags: &["algorithms", "graphics", "rust"],
            status: "unchecked",
            summary: "Hierarchical spatial partitioning reduces N-body repulsion complexity from O(N^2) to O(N log N).",
            content: "# Barnes-Hut Quadtree Force Layout\n\nNaive force-directed graph layouts compute pairwise repulsion in $O(N^2)$, stalling beyond a few hundred nodes.\n\nThe Barnes-Hut algorithm groups distant nodes inside quadtree cells whenever cell width divided by distance is below threshold $\\theta \\approx 0.7$, cutting force computation to $O(N \\log N)$. Implemented in Rust for [[WebAssembly Canvas & Rust UI Hydration]].",
        },
    ];

    for (idx, note) in notes.iter().enumerate() {
        let ts = (now - Duration::days((14 - idx as i64).max(1))).to_rfc3339();
        let tags_json = serde_json::to_string(&note.tags).unwrap_or_else(|_| "[]".into());
        db_query_execute!(
            pool,
            "INSERT INTO knowledge_items (id, user_id, title, content, summary, source_kind, source_url, source_label, tags_json, verification_status, created_at, updated_at) VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12)",
            note.id.to_string(),
            DEMO_USER_ID.to_string(),
            note.title,
            note.content,
            note.summary,
            note.source_kind,
            note.source_url,
            note.source_label,
            tags_json,
            note.status,
            &ts,
            &ts,
        )
        .map_err(|e| AppError::storage(e.to_string()))?;

        // Primary note node
        db_query_execute!(
            pool,
            "INSERT INTO graph_nodes (id, user_id, knowledge_item_id, label, kind, tags_json, source_label, verification_status, summary, created_at, updated_at) VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11)",
            note.id.to_string(),
            DEMO_USER_ID.to_string(),
            note.id.to_string(),
            note.title,
            "note",
            serde_json::to_string(&note.tags).unwrap_or_else(|_| "[]".into()),
            note.source_label,
            note.status,
            note.summary,
            &ts,
            &ts,
        )
        .map_err(|e| AppError::storage(e.to_string()))?;
    }

    // Concept & Source nodes for rich multi-type Obsidian graph
    let c_swr = Uuid::from_u128(0x0192_0002_0000_7000_8000_0000_0000_0001);
    let c_quorum = Uuid::from_u128(0x0192_0002_0000_7000_8000_0000_0000_0002);
    let c_quadtree = Uuid::from_u128(0x0192_0002_0000_7000_8000_0000_0000_0003);
    let c_memory_hard = Uuid::from_u128(0x0192_0002_0000_7000_8000_0000_0000_0004);
    let s_rfc9106 = Uuid::from_u128(0x0192_0003_0000_7000_8000_0000_0000_0001);
    let s_nature = Uuid::from_u128(0x0192_0003_0000_7000_8000_0000_0000_0002);
    let s_iea = Uuid::from_u128(0x0192_0003_0000_7000_8000_0000_0000_0003);

    let extra_nodes = [
        (
            c_swr,
            "Sharp-Wave Ripples",
            "concept",
            r#"["neuroscience","sleep"]"#,
            "verified",
            "150–250 Hz hippocampal oscillations driving memory replay.",
        ),
        (
            c_quorum,
            "Majority Quorum",
            "concept",
            r#"["distributed-systems","consensus"]"#,
            "verified",
            "Intersection property guaranteeing non-overlapping leader decisions.",
        ),
        (
            c_quadtree,
            "Spatial Quadtree",
            "concept",
            r#"["algorithms","graphics"]"#,
            "unchecked",
            "2D hierarchical tree accelerating neighbor search and N-body repulsion.",
        ),
        (
            c_memory_hard,
            "Memory-Hard KDF",
            "concept",
            r#"["cryptography","security"]"#,
            "verified",
            "Key derivation binding cracking throughput to RAM bandwidth.",
        ),
        (
            s_rfc9106,
            "IETF RFC 9106",
            "source",
            r#"["cryptography"]"#,
            "verified",
            "Argon2 memory-hard function specification.",
        ),
        (
            s_nature,
            "Nature Reviews Neuroscience",
            "source",
            r#"["neuroscience"]"#,
            "verified",
            "Peer-reviewed neuroscience synthesis journal.",
        ),
        (
            s_iea,
            "IEA Battery Transitions",
            "source",
            r#"["climate","energy"]"#,
            "disputed",
            "International Energy Agency battery chemistry outlook.",
        ),
    ];

    let ts_now = now.to_rfc3339();
    for (id, label, kind, tags_json, status, summary) in extra_nodes {
        db_query_execute!(
            pool,
            "INSERT INTO graph_nodes (id, user_id, knowledge_item_id, label, kind, tags_json, source_label, verification_status, summary, created_at, updated_at) VALUES ($1, $2, NULL, $3, $4, $5, NULL, $6, $7, $8, $9)",
            id.to_string(),
            DEMO_USER_ID.to_string(),
            label,
            kind,
            tags_json,
            status,
            summary,
            &ts_now,
            &ts_now,
        )
        .map_err(|e| AppError::storage(e.to_string()))?;
    }

    // Rich edges (wikilinks, AI-detected relations, citations)
    let edges = [
        (n_sleep, n_spaced, "enables", "wikilink", 1.0_f64),
        (n_sleep, n_zettelkasten, "anchors schema", "wikilink", 0.8),
        (n_spaced, n_zettelkasten, "reinforces", "wikilink", 1.0),
        (
            n_zettelkasten,
            n_epistemics,
            "requires audit",
            "wikilink",
            1.0,
        ),
        (n_epistemics, n_sodium, "audits benchmarks", "wikilink", 0.9),
        (
            n_epistemics,
            n_argon2,
            "verifies standard",
            "ai_relation",
            0.7,
        ),
        (n_raft, n_crdt, "contrasts consistency", "wikilink", 1.0),
        (n_crdt, n_wasm, "syncs local state", "ai_relation", 0.7),
        (n_wasm, n_barnes_hut, "executes layout", "wikilink", 1.0),
        (
            n_barnes_hut,
            n_zettelkasten,
            "visualizes graph",
            "ai_relation",
            0.8,
        ),
        (n_sleep, c_swr, "driven by", "ai_relation", 0.9),
        (n_raft, c_quorum, "depends on", "ai_relation", 0.9),
        (
            n_barnes_hut,
            c_quadtree,
            "partitions with",
            "ai_relation",
            0.9,
        ),
        (n_argon2, c_memory_hard, "implements", "ai_relation", 0.9),
        (n_argon2, s_rfc9106, "cites", "citation", 1.0),
        (n_sleep, s_nature, "cites", "citation", 1.0),
        (n_sodium, s_iea, "cites", "citation", 0.8),
    ];

    for (src, dst, rel, kind, weight) in edges {
        db_query_execute!(
            pool,
            "INSERT INTO graph_edges (id, user_id, source_id, target_id, relation, kind, weight, created_at) VALUES ($1, $2, $3, $4, $5, $6, $7, $8)",
            Uuid::new_v4().to_string(),
            DEMO_USER_ID.to_string(),
            src.to_string(),
            dst.to_string(),
            rel,
            kind,
            weight,
            &ts_now,
        )
        .map_err(|e| AppError::storage(e.to_string()))?;
    }

    // Seed 2 realistic verification runs with timestamped claims & citations
    let run1_id = Uuid::from_u128(0x0192_0004_0000_7000_8000_0000_0000_0001);
    let run1_ts = (now - Duration::hours(18)).to_rfc3339();
    db_query_execute!(
        pool,
        "INSERT INTO verification_runs (id, user_id, knowledge_item_id, knowledge_title, topic, provider_name, model_name, status, created_at, completed_at) VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)",
        run1_id.to_string(),
        DEMO_USER_ID.to_string(),
        n_sodium.to_string(),
        "Sodium-Ion Grid Storage Economics",
        Some("energy"),
        "gemini",
        "gemini-2.5-flash",
        "completed",
        &run1_ts,
        &run1_ts,
    )
    .map_err(|e| AppError::storage(e.to_string()))?;

    let sodium_c1_cites = vec![EvidenceCitation {
        title: "IEA Global EV & Battery Outlook — Sodium-Ion Energy Density".into(),
        url: "https://www.iea.org/reports/batteries-and-secure-energy-transitions".into(),
        snippet: "First- and second-generation commercial sodium-ion cells operate around 140–175 Wh/kg at the cell level (lower at pack level), well below 350 Wh/kg.".into(),
        retrieved_at: now - Duration::hours(18),
    }];
    let sodium_c2_cites = vec![EvidenceCitation {
        title: "Nature Energy — Low-Temperature Kinetics in Sodium-Ion Electrolytes".into(),
        url: "https://www.nature.com/nenergy/".into(),
        snippet: "Hard-carbon anode sodium-ion cells typically retain 85–90% capacity at -20 °C compared to steeper drop-offs in conventional LFP packs.".into(),
        retrieved_at: now - Duration::hours(18),
    }];

    db_query_execute!(
        pool,
        "INSERT INTO verification_claims (id, run_id, knowledge_item_id, claim_text, search_queries_json, verdict, confidence, rationale, citations_json, user_decision, user_note, checked_at) VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12)",
        Uuid::new_v4().to_string(),
        run1_id.to_string(),
        n_sodium.to_string(),
        "Commercial sodium-ion cells already exceed 350 Wh/kg gravimetric energy density at the pack level.",
        r#"["commercial sodium-ion battery Wh/kg pack level 2025 2026","CATL sodium-ion energy density IEA"]"#,
        "disputed",
        0.94_f64,
        "Commercial sodium-ion cells currently deliver roughly 140–175 Wh/kg at the cell level and ~120–145 Wh/kg at the pack level, far below the claimed 350 Wh/kg figure.",
        serde_json::to_string(&sodium_c1_cites).unwrap_or_else(|_| "[]".into()),
        "pending",
        Option::<String>::None,
        &run1_ts,
    )
    .map_err(|e| AppError::storage(e.to_string()))?;

    db_query_execute!(
        pool,
        "INSERT INTO verification_claims (id, run_id, knowledge_item_id, claim_text, search_queries_json, verdict, confidence, rationale, citations_json, user_decision, user_note, checked_at) VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12)",
        Uuid::new_v4().to_string(),
        run1_id.to_string(),
        n_sodium.to_string(),
        "Sodium-ion chemistry exhibits stronger low-temperature discharge retention than standard LFP cells below -10 °C.",
        r#"["sodium-ion vs LFP cold temperature performance -20C"]"#,
        "supported",
        0.89_f64,
        "Published electrochemical benchmarks consistently confirm higher capacity retention for sodium-ion cells below -10 °C compared to standard LFP cells.",
        serde_json::to_string(&sodium_c2_cites).unwrap_or_else(|_| "[]".into()),
        "accepted",
        Some("Confirmed against IEA 2025 battery brief.".to_string()),
        &run1_ts,
    )
    .map_err(|e| AppError::storage(e.to_string()))?;

    let run2_id = Uuid::from_u128(0x0192_0004_0000_7000_8000_0000_0000_0002);
    let run2_ts = (now - Duration::days(3)).to_rfc3339();
    db_query_execute!(
        pool,
        "INSERT INTO verification_runs (id, user_id, knowledge_item_id, knowledge_title, topic, provider_name, model_name, status, created_at, completed_at) VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)",
        run2_id.to_string(),
        DEMO_USER_ID.to_string(),
        n_crdt.to_string(),
        "CRDTs & Local-First Sync",
        Some("distributed-systems"),
        "ollama",
        "llama3.2",
        "completed",
        &run2_ts,
        &run2_ts,
    )
    .map_err(|e| AppError::storage(e.to_string()))?;

    let crdt_c1_cites = vec![EvidenceCitation {
        title: "Kleppmann — Local-First Software & Tombstone Compaction".into(),
        url: "https://www.inkandswitch.com/local-first/".into(),
        snippet: "While CRDTs allow coordination-free merging, causal metadata and tombstones still require compaction strategies or epoch coordination in long-lived documents.".into(),
        retrieved_at: now - Duration::days(3),
    }];

    db_query_execute!(
        pool,
        "INSERT INTO verification_claims (id, run_id, knowledge_item_id, claim_text, search_queries_json, verdict, confidence, rationale, citations_json, user_decision, user_note, checked_at) VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12)",
        Uuid::new_v4().to_string(),
        run2_id.to_string(),
        n_crdt.to_string(),
        "CRDTs completely eliminate the need for any central server or garbage collection of tombstones.",
        r#"["CRDT tombstone garbage collection coordination requirement"]"#,
        "disputed",
        0.91_f64,
        "CRDTs remove synchronous coordination for writes, but pruning tombstones safely still requires causal stability detection or periodic compaction.",
        serde_json::to_string(&crdt_c1_cites).unwrap_or_else(|_| "[]".into()),
        "pending",
        Option::<String>::None,
        &run2_ts,
    )
    .map_err(|e| AppError::storage(e.to_string()))?;

    db_query_execute!(
        pool,
        "INSERT INTO verification_claims (id, run_id, knowledge_item_id, claim_text, search_queries_json, verdict, confidence, rationale, citations_json, user_decision, user_note, checked_at) VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12)",
        Uuid::new_v4().to_string(),
        run2_id.to_string(),
        n_crdt.to_string(),
        "Rich text collaborative editors using RGA or Fugue scale to hundreds of thousands of edits with low memory overhead when compacted.",
        r#"["Fugue CRDT memory benchmark 260k edits automerge loro"]"#,
        "supported",
        0.86_f64,
        "Benchmarks on the Martin Kleppmann 260k-edit trace show modern columnar/run-length-encoded CRDTs (Automerge, Yjs, Loro) achieve compact memory footprints.",
        serde_json::to_string(&crdt_c1_cites).unwrap_or_else(|_| "[]".into()),
        "accepted",
        Option::<String>::None,
        &run2_ts,
    )
    .map_err(|e| AppError::storage(e.to_string()))?;

    Ok(())
}
