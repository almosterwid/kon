use dioxus::prelude::*;

#[component]
pub fn NeuralBackground(theme: String, reduced_motion: bool) -> Element {
    #[cfg(target_arch = "wasm32")]
    {
        wasm_impl::use_neural_canvas(theme.clone(), reduced_motion);
    }
    let _ = &theme;

    rsx! {
        canvas {
            id: "nv-neural-bg",
            class: "nv-neural-canvas",
            "aria-hidden": "true",
        }
    }
}

#[cfg(target_arch = "wasm32")]
mod wasm_impl {
    use std::{cell::RefCell, rc::Rc};

    use dioxus::prelude::*;
    use wasm_bindgen::{closure::Closure, JsCast, JsValue};
    use web_sys::{CanvasRenderingContext2d, HtmlCanvasElement, MouseEvent};

    struct Neuron {
        x: f64,
        y: f64,
        vx: f64,
        vy: f64,
        radius: f64,
        phase: f64,
        accent: u8, // 0 = sapphire, 1 = violet, 2 = phoenix ember
    }

    struct BgState {
        neurons: Vec<Neuron>,
        width: f64,
        height: f64,
        dpr: f64,
        mouse_x: f64,
        mouse_y: f64,
        mouse_active: bool,
        theme: String,
        reduced_motion: bool,
        time: f64,
        frame_tick: u32,
        raf_id: Option<i32>,
    }

    impl BgState {
        fn new(width: f64, height: f64, dpr: f64, theme: String, reduced_motion: bool) -> Self {
            // Keep particle count light on phones/tablets for smooth scrolling and low battery use
            let count = if width < 768.0 {
                ((width * height) / 26_000.0).clamp(16.0, 26.0) as usize
            } else {
                ((width * height) / 20_000.0).clamp(36.0, 72.0) as usize
            };
            let mut neurons = Vec::with_capacity(count);
            // Deterministic LCG for smooth repeatable dispersion without OS RNG in WASM
            let mut seed: u64 = 0x9E37_79B9_7F4A_7C15;
            let mut next_f = || {
                seed = seed
                    .wrapping_mul(6364136223846793005)
                    .wrapping_add(1442695040888963407);
                ((seed >> 33) as f64) / (u32::MAX as f64 * 0.5)
            };

            for i in 0..count {
                let angle = next_f() * std::f64::consts::TAU;
                let speed = 0.14 + next_f() * 0.30;
                let accent = if i % 9 == 0 {
                    2
                } else if i % 3 == 0 {
                    1
                } else {
                    0
                };
                neurons.push(Neuron {
                    x: next_f() * width,
                    y: next_f() * height,
                    vx: angle.cos() * speed,
                    vy: angle.sin() * speed,
                    radius: 1.6 + next_f() * 2.1,
                    phase: next_f() * std::f64::consts::TAU,
                    accent,
                });
            }

            Self {
                neurons,
                width,
                height,
                dpr,
                mouse_x: -9999.0,
                mouse_y: -9999.0,
                mouse_active: false,
                theme,
                reduced_motion,
                time: 0.0,
                frame_tick: 0,
                raf_id: None,
            }
        }

        fn step(&mut self) {
            if self.reduced_motion {
                return;
            }
            self.time += 0.016;
            for n in &mut self.neurons {
                if self.mouse_active {
                    let dx = self.mouse_x - n.x;
                    let dy = self.mouse_y - n.y;
                    let dist_sq = dx * dx + dy * dy;
                    if dist_sq > 25.0 && dist_sq < 210.0 * 210.0 {
                        let dist = dist_sq.sqrt();
                        let pull = (1.0 - dist / 210.0) * 0.018;
                        n.vx += (dx / dist) * pull;
                        n.vy += (dy / dist) * pull;
                    }
                }

                n.vx *= 0.996;
                n.vy *= 0.996;
                let speed = (n.vx * n.vx + n.vy * n.vy).sqrt();
                if speed < 0.12 {
                    n.vx += (self.time + n.phase).cos() * 0.004;
                    n.vy += (self.time + n.phase).sin() * 0.004;
                } else if speed > 0.72 {
                    n.vx = (n.vx / speed) * 0.72;
                    n.vy = (n.vy / speed) * 0.72;
                }

                n.x += n.vx;
                n.y += n.vy;

                if n.x < -30.0 {
                    n.x = self.width + 30.0;
                } else if n.x > self.width + 30.0 {
                    n.x = -30.0;
                }
                if n.y < -30.0 {
                    n.y = self.height + 30.0;
                } else if n.y > self.height + 30.0 {
                    n.y = -30.0;
                }
            }
        }

        fn draw(&self, ctx: &CanvasRenderingContext2d) {
            let _ = ctx.set_transform(self.dpr, 0.0, 0.0, self.dpr, 0.0, 0.0);
            ctx.clear_rect(0.0, 0.0, self.width, self.height);

            let max_dist = 175.0_f64;
            let max_dist_sq = max_dist * max_dist;
            let len = self.neurons.len();

            // 1. Synaptic fibers & traveling pulses
            ctx.set_line_width(1.05);
            for i in 0..len {
                let a = &self.neurons[i];
                for j in (i + 1)..len {
                    let b = &self.neurons[j];
                    let dx = b.x - a.x;
                    let dy = b.y - a.y;
                    let d2 = dx * dx + dy * dy;
                    if d2 > max_dist_sq {
                        continue;
                    }
                    let dist = d2.sqrt();
                    let proximity = 1.0 - (dist / max_dist);

                    let cursor_boost = if self.mouse_active {
                        let mx = (a.x + b.x) * 0.5 - self.mouse_x;
                        let my = (a.y + b.y) * 0.5 - self.mouse_y;
                        let md = (mx * mx + my * my).sqrt();
                        if md < 190.0 {
                            (1.0 - md / 190.0) * 0.34
                        } else {
                            0.0
                        }
                    } else {
                        0.0
                    };

                    let is_cyber = self.theme == "cyberpunk";
                    let is_dark = self.theme != "light";

                    let alpha = if is_cyber {
                        (proximity * 0.34 + cursor_boost).min(0.74)
                    } else if is_dark {
                        (proximity * 0.30 + cursor_boost).min(0.68)
                    } else {
                        (proximity * 0.24 + cursor_boost * 0.75).min(0.52)
                    };

                    let stroke = if is_cyber {
                        if a.accent == 1 || b.accent == 1 {
                            format!("rgba(0, 229, 255, {alpha:.3})")
                        } else {
                            format!("rgba(252, 238, 10, {alpha:.3})")
                        }
                    } else if a.accent == 2 || b.accent == 2 {
                        if is_dark {
                            format!("rgba(238, 118, 66, {alpha:.3})")
                        } else {
                            format!("rgba(217, 72, 38, {alpha:.3})")
                        }
                    } else if a.accent == 1 || b.accent == 1 {
                        if is_dark {
                            format!("rgba(139, 124, 255, {alpha:.3})")
                        } else {
                            format!("rgba(109, 40, 217, {alpha:.3})")
                        }
                    } else if is_dark {
                        format!("rgba(79, 139, 255, {alpha:.3})")
                    } else {
                        format!("rgba(37, 99, 235, {alpha:.3})")
                    };

                    ctx.set_stroke_style_str(&stroke);
                    ctx.begin_path();
                    ctx.move_to(a.x, a.y);
                    ctx.line_to(b.x, b.y);
                    ctx.stroke();

                    // Traveling action-potential pulse on subset of synapses
                    if !self.reduced_motion && (i + j) % 5 == 0 && proximity > 0.32 {
                        let t = ((self.time * 0.42 + (i as f64) * 0.37) % 1.0).abs();
                        let px = a.x + dx * t;
                        let py = a.y + dy * t;
                        let pulse_alpha = (proximity * 0.85).min(0.85);
                        let pcolor = if is_cyber {
                            format!("rgba(252, 238, 10, {pulse_alpha:.3})")
                        } else if a.accent == 2 {
                            format!("rgba(244, 182, 89, {pulse_alpha:.3})")
                        } else if is_dark {
                            format!("rgba(147, 197, 253, {pulse_alpha:.3})")
                        } else {
                            format!("rgba(37, 99, 235, {pulse_alpha:.3})")
                        };
                        ctx.set_fill_style_str(&pcolor);
                        ctx.begin_path();
                        let _ = ctx.arc(px, py, 1.85, 0.0, std::f64::consts::TAU);
                        ctx.fill();
                    }
                }
            }

            // 2. Luminous neuron somas
            let is_cyber = self.theme == "cyberpunk";
            let is_dark = self.theme != "light";
            for n in &self.neurons {
                let pulse = if self.reduced_motion {
                    0.5
                } else {
                    0.5 + 0.5 * (self.time * 1.45 + n.phase).sin()
                };
                let (rgb, glow_a, core_a) = if is_cyber {
                    match n.accent {
                        1 => ("0, 229, 255", 0.22 + pulse * 0.14, 0.82),
                        2 => ("255, 42, 95", 0.18 + pulse * 0.12, 0.74),
                        _ => ("252, 238, 10", 0.24 + pulse * 0.16, 0.88),
                    }
                } else {
                    match (n.accent, is_dark) {
                        (2, true) => ("240, 128, 68", 0.22 + pulse * 0.14, 0.78),
                        (2, false) => ("217, 72, 38", 0.16 + pulse * 0.08, 0.62),
                        (1, true) => ("139, 124, 255", 0.22 + pulse * 0.14, 0.78),
                        (1, false) => ("109, 40, 217", 0.14 + pulse * 0.08, 0.58),
                        (_, true) => ("79, 139, 255", 0.24 + pulse * 0.15, 0.82),
                        (_, false) => ("37, 99, 235", 0.15 + pulse * 0.09, 0.60),
                    }
                };

                // Soft outer halo
                ctx.set_fill_style_str(&format!("rgba({rgb}, {glow_a:.3})"));
                ctx.begin_path();
                let _ = ctx.arc(
                    n.x,
                    n.y,
                    n.radius * (3.1 + pulse * 0.7),
                    0.0,
                    std::f64::consts::TAU,
                );
                ctx.fill();

                // Crisp core
                ctx.set_fill_style_str(&format!("rgba({rgb}, {core_a:.3})"));
                ctx.begin_path();
                let _ = ctx.arc(n.x, n.y, n.radius, 0.0, std::f64::consts::TAU);
                ctx.fill();
            }
        }
    }

    pub fn use_neural_canvas(theme: String, reduced_motion: bool) {
        let state_ref: Signal<Option<Rc<RefCell<BgState>>>> = use_signal(|| None);

        // Sync reactive theme/motion toggles immediately on every render
        if let Some(st) = state_ref.read().as_ref() {
            let mut s = st.borrow_mut();
            let changed = s.theme != theme || s.reduced_motion != reduced_motion;
            s.theme = theme.clone();
            s.reduced_motion = reduced_motion;
            if changed {
                if let Some(win) = web_sys::window() {
                    if let Some(doc) = win.document() {
                        if let Some(el) = doc.get_element_by_id("nv-neural-bg") {
                            if let Ok(canvas) = el.dyn_into::<HtmlCanvasElement>() {
                                if let Ok(Some(ctx_obj)) = canvas.get_context("2d") {
                                    if let Ok(ctx) = ctx_obj.dyn_into::<CanvasRenderingContext2d>()
                                    {
                                        s.draw(&ctx);
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }

        let mut state_ref_init = state_ref;
        use_effect(move || {
            if state_ref_init.read().is_some() {
                return;
            }
            let Some(window) = web_sys::window() else {
                return;
            };
            let Some(document) = window.document() else {
                return;
            };
            let Some(el) = document.get_element_by_id("nv-neural-bg") else {
                return;
            };
            let Ok(canvas) = el.dyn_into::<HtmlCanvasElement>() else {
                return;
            };
            let Ok(Some(ctx_obj)) = canvas.get_context("2d") else {
                return;
            };
            let Ok(ctx) = ctx_obj.dyn_into::<CanvasRenderingContext2d>() else {
                return;
            };

            let w = window
                .inner_width()
                .ok()
                .and_then(|v| v.as_f64())
                .unwrap_or(1280.0);
            let h = window
                .inner_height()
                .ok()
                .and_then(|v| v.as_f64())
                .unwrap_or(800.0);
            let dpr = if w < 768.0 {
                window.device_pixel_ratio().clamp(1.0, 1.5)
            } else {
                window.device_pixel_ratio().clamp(1.0, 2.0)
            };
            canvas.set_width((w * dpr) as u32);
            canvas.set_height((h * dpr) as u32);

            let state = Rc::new(RefCell::new(BgState::new(
                w,
                h,
                dpr,
                theme.clone(),
                reduced_motion,
            )));
            state_ref_init.set(Some(state.clone()));

            // Pointer listener
            let st_mouse = state.clone();
            let on_move = Closure::<dyn FnMut(MouseEvent)>::new(move |evt: MouseEvent| {
                let mut s = st_mouse.borrow_mut();
                s.mouse_x = f64::from(evt.client_x());
                s.mouse_y = f64::from(evt.client_y());
                s.mouse_active = true;
            });
            let _ = window
                .add_event_listener_with_callback("mousemove", on_move.as_ref().unchecked_ref());
            on_move.forget();

            // Resize listener
            let st_resize = state.clone();
            let canvas_resize = canvas.clone();
            let win_resize = window.clone();
            let on_resize = Closure::<dyn FnMut(JsValue)>::new(move |_| {
                let nw = win_resize
                    .inner_width()
                    .ok()
                    .and_then(|v| v.as_f64())
                    .unwrap_or(1280.0);
                let nh = win_resize
                    .inner_height()
                    .ok()
                    .and_then(|v| v.as_f64())
                    .unwrap_or(800.0);
                let ndpr = win_resize.device_pixel_ratio().clamp(1.0, 2.0);
                canvas_resize.set_width((nw * ndpr) as u32);
                canvas_resize.set_height((nh * ndpr) as u32);
                let mut s = st_resize.borrow_mut();
                s.width = nw;
                s.height = nh;
                s.dpr = ndpr;
            });
            let _ = window
                .add_event_listener_with_callback("resize", on_resize.as_ref().unchecked_ref());
            on_resize.forget();

            // Animation frame loop (throttled on phones, paused when tab hidden or reduced_motion)
            type RafSlot = Rc<RefCell<Option<Closure<dyn FnMut()>>>>;
            let f: RafSlot = Rc::new(RefCell::new(None));
            let g = f.clone();
            let st_anim = state.clone();
            let win_anim = window.clone();
            let doc_anim = document.clone();
            // Draw frame 0 immediately
            st_anim.borrow().draw(&ctx);
            *g.borrow_mut() = Some(Closure::new(move || {
                {
                    let mut s = st_anim.borrow_mut();
                    s.frame_tick = s.frame_tick.wrapping_add(1);
                    let is_mobile = s.width < 768.0;
                    let should_draw = !doc_anim.hidden()
                        && !s.reduced_motion
                        && (!is_mobile || (s.frame_tick & 1) == 0);
                    if should_draw {
                        s.step();
                        s.draw(&ctx);
                    }
                }
                if let Some(cb) = f.borrow().as_ref() {
                    let id = win_anim
                        .request_animation_frame(cb.as_ref().unchecked_ref())
                        .ok();
                    st_anim.borrow_mut().raf_id = id;
                }
            }));

            if let Some(cb) = g.borrow().as_ref() {
                let _ = window.request_animation_frame(cb.as_ref().unchecked_ref());
            };
        });
    }
}
