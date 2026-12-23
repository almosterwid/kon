use dioxus::prelude::*;
use neurovault_core::{GraphNode, KnowledgeGraphSnapshot};
use neurovault_graph::{ColorMode, GraphFilter};
use uuid::Uuid;

#[component]
pub fn GraphCanvas(
    canvas_id: String,
    snapshot: KnowledgeGraphSnapshot,
    filter: GraphFilter,
    color_mode: ColorMode,
    is_dark: bool,
    #[props(default = false)] is_cyberpunk: bool,
    reduced_motion: bool,
    height_class: String,
    fit_trigger: u64,
    reheat_trigger: u64,
    #[props(default = false)] connect_mode: bool,
    #[props(default = (0, 1.0))] zoom_req: (u64, f64),
    #[props(default = (0, None))] focus_req: (u64, Option<Uuid>),
    #[props(default = (0, None))] pin_req: (u64, Option<(Uuid, bool)>),
    on_select: EventHandler<Option<GraphNode>>,
    #[props(default)] on_hover: Option<EventHandler<Option<GraphNode>>>,
    #[props(default)] on_double_click: Option<EventHandler<GraphNode>>,
    #[props(default)] on_zoom_change: Option<EventHandler<u32>>,
    #[props(default)] on_connect: Option<EventHandler<(GraphNode, GraphNode)>>,
    #[props(default)] on_delete_key: Option<EventHandler<GraphNode>>,
) -> Element {
    #[cfg(target_arch = "wasm32")]
    {
        wasm_graph::use_force_graph(
            canvas_id.clone(),
            snapshot.clone(),
            filter.clone(),
            color_mode,
            is_dark,
            is_cyberpunk,
            reduced_motion,
            fit_trigger,
            reheat_trigger,
            connect_mode,
            zoom_req,
            focus_req,
            pin_req,
            on_select,
            on_hover,
            on_double_click,
            on_zoom_change,
            on_connect,
            on_delete_key,
        );
    }

    let _ = (
        &snapshot,
        &filter,
        color_mode,
        is_dark,
        is_cyberpunk,
        reduced_motion,
        fit_trigger,
        reheat_trigger,
        connect_mode,
        zoom_req,
        focus_req,
        pin_req,
        &on_select,
        &on_hover,
        &on_double_click,
        &on_zoom_change,
        &on_connect,
        &on_delete_key,
    );

    let cursor_cls = if connect_mode {
        "block w-full h-full cursor-crosshair"
    } else {
        "block w-full h-full cursor-grab active:cursor-grabbing"
    };

    rsx! {
        div { class: "relative w-full overflow-hidden rounded-[20px] {height_class}",
            canvas {
                id: "{canvas_id}",
                class: "{cursor_cls}",
                style: "touch-action: none;",
                "aria-label": "Interactive Kon Knowledge Graph",
                tabindex: "0",
            }
        }
    }
}

#[cfg(target_arch = "wasm32")]
mod wasm_graph {
    use std::{cell::RefCell, rc::Rc};

    use dioxus::prelude::*;
    use neurovault_core::{EdgeKind, GraphNode, KnowledgeGraphSnapshot, NodeKind};
    use neurovault_graph::{ColorMode, ForceGraphEngine, GraphFilter};
    use uuid::Uuid;
    use wasm_bindgen::{closure::Closure, JsCast};
    use web_sys::{
        CanvasRenderingContext2d, HtmlCanvasElement, KeyboardEvent, MouseEvent, WheelEvent,
    };

    fn snapshot_fingerprint(snap: &KnowledgeGraphSnapshot) -> u64 {
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        let mix = |acc: &mut u64, v: u64| {
            *acc ^= v;
            *acc = acc.wrapping_mul(0x0000_0100_0000_01b3);
        };
        mix(&mut h, snap.nodes.len() as u64);
        mix(&mut h, snap.edges.len() as u64);
        for n in &snap.nodes {
            mix(&mut h, n.id.as_u128() as u64);
            mix(&mut h, n.degree as u64);
        }
        for e in &snap.edges {
            mix(&mut h, e.id.as_u128() as u64);
            mix(&mut h, e.relation.len() as u64);
        }
        h
    }

    struct CanvasGraphController {
        engine: ForceGraphEngine,
        color_mode: ColorMode,
        is_dark: bool,
        is_cyberpunk: bool,
        reduced_motion: bool,
        connect_mode: bool,
        connect_source: Option<usize>,
        connect_via_drag: bool,
        dpr: f64,
        panning: bool,
        drag_moved: bool,
        last_mx: f64,
        last_my: f64,
        last_reported_hover: Option<usize>,
        last_reported_zoom: u32,
    }

    impl CanvasGraphController {
        fn new(
            color_mode: ColorMode,
            is_dark: bool,
            is_cyberpunk: bool,
            reduced_motion: bool,
            connect_mode: bool,
        ) -> Self {
            Self {
                engine: ForceGraphEngine::new(),
                color_mode,
                is_dark,
                is_cyberpunk,
                reduced_motion,
                connect_mode,
                connect_source: None,
                connect_via_drag: false,
                dpr: 1.0,
                panning: false,
                drag_moved: false,
                last_mx: 0.0,
                last_my: 0.0,
                last_reported_hover: None,
                last_reported_zoom: 100,
            }
        }

        fn sync_canvas_size(&mut self, canvas: &HtmlCanvasElement) {
            let rect = canvas.get_bounding_client_rect();
            let w = rect.width().max(260.0);
            let h = rect.height().max(240.0);
            let dpr = web_sys::window()
                .map(|win| win.device_pixel_ratio().clamp(1.0, 2.0))
                .unwrap_or(1.0);
            let target_w = (w * dpr) as u32;
            let target_h = (h * dpr) as u32;
            if canvas.width() != target_w || canvas.height() != target_h {
                canvas.set_width(target_w);
                canvas.set_height(target_h);
            }
            self.dpr = dpr;
            self.engine.viewport.width = w;
            self.engine.viewport.height = h;
        }

        fn emit_zoom(&mut self, on_zoom: &Option<EventHandler<u32>>) {
            let pct = (self.engine.viewport.zoom * 100.0).round() as u32;
            if pct != self.last_reported_zoom {
                self.last_reported_zoom = pct;
                if let Some(cb) = on_zoom {
                    cb.call(pct);
                }
            }
        }

        fn draw(&self, ctx: &CanvasRenderingContext2d) {
            let w = self.engine.viewport.width;
            let h = self.engine.viewport.height;
            let _ = ctx.set_transform(self.dpr, 0.0, 0.0, self.dpr, 0.0, 0.0);
            ctx.clear_rect(0.0, 0.0, w, h);

            let active_focus = self.engine.hovered.or(self.engine.selected);
            let highlight_set = active_focus.map(|idx| self.engine.neighbor_set(idx));

            // 1. Draw edges
            for &(s, t, kind, _, ref rel) in &self.engine.edges {
                let ns = &self.engine.nodes[s];
                let nt = &self.engine.nodes[t];
                if !ns.visible || !nt.visible {
                    continue;
                }
                let (x1, y1) = self.engine.viewport.world_to_screen(ns.x, ns.y);
                let (x2, y2) = self.engine.viewport.world_to_screen(nt.x, nt.y);

                if (x1 < -60.0 && x2 < -60.0)
                    || (x1 > w + 60.0 && x2 > w + 60.0)
                    || (y1 < -60.0 && y2 < -60.0)
                    || (y1 > h + 60.0 && y2 > h + 60.0)
                {
                    continue;
                }

                let is_connected = active_focus.map(|f| f == s || f == t).unwrap_or(false);

                let (stroke, width) = if is_connected {
                    if self.is_cyberpunk {
                        ("rgba(252, 238, 10, 0.92)", 2.0)
                    } else if self.is_dark {
                        ("rgba(122, 175, 255, 0.85)", 1.9)
                    } else {
                        ("rgba(37, 99, 235, 0.78)", 1.9)
                    }
                } else if highlight_set.is_some() {
                    if self.is_dark {
                        ("rgba(148, 163, 184, 0.08)", 0.9)
                    } else {
                        ("rgba(51, 65, 85, 0.08)", 0.9)
                    }
                } else if self.is_cyberpunk {
                    match kind {
                        EdgeKind::Wikilink => ("rgba(252, 238, 10, 0.36)", 1.25),
                        EdgeKind::AiRelation => ("rgba(0, 229, 255, 0.34)", 1.15),
                        EdgeKind::Citation => ("rgba(255, 42, 95, 0.36)", 1.15),
                        _ => ("rgba(148, 163, 184, 0.24)", 1.0),
                    }
                } else {
                    match (kind, self.is_dark) {
                        (EdgeKind::Wikilink, true) => ("rgba(129, 169, 240, 0.34)", 1.25),
                        (EdgeKind::Wikilink, false) => ("rgba(37, 99, 235, 0.28)", 1.25),
                        (EdgeKind::AiRelation, true) => ("rgba(155, 139, 255, 0.28)", 1.15),
                        (EdgeKind::AiRelation, false) => ("rgba(109, 40, 217, 0.24)", 1.15),
                        (EdgeKind::Citation, true) => ("rgba(244, 158, 89, 0.32)", 1.15),
                        (EdgeKind::Citation, false) => ("rgba(217, 72, 38, 0.26)", 1.15),
                        (_, true) => ("rgba(148, 163, 184, 0.22)", 1.0),
                        (_, false) => ("rgba(100, 116, 139, 0.22)", 1.0),
                    }
                };

                ctx.set_stroke_style_str(stroke);
                ctx.set_line_width(width);
                ctx.begin_path();
                ctx.move_to(x1, y1);
                ctx.line_to(x2, y2);
                ctx.stroke();

                if is_connected && self.engine.viewport.zoom >= 0.65 && !rel.is_empty() {
                    let mx = (x1 + x2) * 0.5;
                    let my = (y1 + y2) * 0.5;
                    ctx.set_font("500 10px 'JetBrains Mono', monospace");
                    ctx.set_text_align("center");
                    ctx.set_fill_style_str(if self.is_dark {
                        "rgba(203, 213, 225, 0.85)"
                    } else {
                        "rgba(30, 41, 59, 0.82)"
                    });
                    let _ = ctx.fill_text(rel, mx, my - 4.0);
                }
            }

            // 2. Draw nodes + labels
            let show_all_labels =
                self.engine.viewport.zoom >= 0.68 || self.engine.nodes.len() <= 35;
            for (idx, item) in self.engine.nodes.iter().enumerate() {
                if !item.visible {
                    continue;
                }
                let (sx, sy) = self.engine.viewport.world_to_screen(item.x, item.y);
                if sx < -40.0 || sx > w + 40.0 || sy < -40.0 || sy > h + 40.0 {
                    continue;
                }

                let is_hovered = self.engine.hovered == Some(idx);
                let is_selected = self.engine.selected == Some(idx);
                let is_neighbor = highlight_set
                    .as_ref()
                    .map(|set| set.contains(&idx))
                    .unwrap_or(true);

                let color = ForceGraphEngine::node_color(&item.node, self.color_mode, self.is_dark);
                let r = (item.radius * self.engine.viewport.zoom.sqrt()).clamp(4.5, 22.0);

                ctx.save();
                if !is_neighbor {
                    ctx.set_global_alpha(0.18);
                }

                if is_hovered || is_selected || item.node.degree >= 4 {
                    ctx.set_fill_style_str(color);
                    ctx.set_global_alpha(if is_hovered || is_selected {
                        0.28
                    } else {
                        0.14
                    });
                    ctx.begin_path();
                    let _ = ctx.arc(sx, sy, r + 6.5, 0.0, std::f64::consts::TAU);
                    ctx.fill();
                    ctx.set_global_alpha(if is_neighbor { 1.0 } else { 0.18 });
                }

                // Pinned anchor ring
                if item.pinned {
                    ctx.set_stroke_style_str("#F4B659");
                    ctx.set_line_width(1.4);
                    ctx.begin_path();
                    let _ = ctx.arc(sx, sy, r + 4.5, 0.0, std::f64::consts::TAU);
                    ctx.stroke();
                }

                ctx.set_fill_style_str(color);
                ctx.begin_path();
                match item.node.kind {
                    NodeKind::Note => {
                        let _ = ctx.arc(sx, sy, r, 0.0, std::f64::consts::TAU);
                    }
                    NodeKind::Concept => {
                        let d = r * 1.18;
                        ctx.move_to(sx, sy - d);
                        ctx.line_to(sx + d, sy);
                        ctx.line_to(sx, sy + d);
                        ctx.line_to(sx - d, sy);
                        ctx.close_path();
                    }
                    NodeKind::Source => {
                        let s = r * 0.96;
                        ctx.rect(sx - s, sy - s, s * 2.0, s * 2.0);
                    }
                }
                ctx.fill();

                ctx.set_stroke_style_str(if is_selected {
                    if self.is_cyberpunk {
                        "#FCEE0A"
                    } else {
                        "#F4B659"
                    }
                } else if is_hovered {
                    "#FFFFFF"
                } else if self.is_dark {
                    "rgba(6, 10, 20, 0.85)"
                } else {
                    "rgba(255, 255, 255, 0.9)"
                });
                ctx.set_line_width(if is_selected || is_hovered { 2.2 } else { 1.3 });
                ctx.stroke();

                // Highlight ring when node is active source or hovered target of visual Connect wire
                if self.connect_source == Some(idx)
                    || (self.connect_source.is_some()
                        && self.engine.hovered == Some(idx)
                        && self.connect_source != Some(idx))
                {
                    let ring_color = if self.is_cyberpunk {
                        "#FCEE0A"
                    } else if self.is_dark {
                        "#5B93FF"
                    } else {
                        "#2563EB"
                    };
                    ctx.set_stroke_style_str(ring_color);
                    ctx.set_line_width(2.4);
                    ctx.begin_path();
                    let _ = ctx.arc(sx, sy, r + 7.5, 0.0, std::f64::consts::TAU);
                    ctx.stroke();
                }

                if show_all_labels
                    || is_hovered
                    || is_selected
                    || (highlight_set.is_some() && is_neighbor)
                {
                    let label =
                        if item.node.label.chars().count() > 28 && !is_hovered && !is_selected {
                            let cut: String = item.node.label.chars().take(26).collect();
                            format!("{cut}…")
                        } else {
                            item.node.label.clone()
                        };
                    ctx.set_font(if is_hovered || is_selected {
                        "600 12px 'Plus Jakarta Sans', 'Noto Sans Myanmar', -apple-system, sans-serif"
                    } else {
                        "500 11.5px 'Plus Jakarta Sans', 'Noto Sans Myanmar', -apple-system, sans-serif"
                    });
                    ctx.set_text_align("center");
                    ctx.set_fill_style_str(if self.is_dark {
                        if is_hovered || is_selected {
                            "#FFFFFF"
                        } else {
                            "rgba(226, 232, 240, 0.86)"
                        }
                    } else if is_hovered || is_selected {
                        "#0B1220"
                    } else {
                        "rgba(15, 23, 42, 0.82)"
                    });
                    let _ = ctx.fill_text(&label, sx, sy + r + 14.5);
                }

                ctx.restore();
            }

            // 3. Interactive Rubber-Band Connection Wire (Connect Mode or Shift+Drag)
            if let Some(src_idx) = self.connect_source {
                if let Some(src) = self.engine.nodes.get(src_idx) {
                    let (x1, y1) = self.engine.viewport.world_to_screen(src.x, src.y);
                    let (x2, y2, snapped) = match self.engine.hovered {
                        Some(tgt_idx) if tgt_idx != src_idx => {
                            let tgt = &self.engine.nodes[tgt_idx];
                            let (tx, ty) = self.engine.viewport.world_to_screen(tgt.x, tgt.y);
                            (tx, ty, true)
                        }
                        _ => (self.last_mx, self.last_my, false),
                    };
                    let wire_color = if self.is_cyberpunk {
                        "#FCEE0A"
                    } else if self.is_dark {
                        "#5B93FF"
                    } else {
                        "#2563EB"
                    };
                    ctx.save();
                    ctx.set_stroke_style_str(wire_color);
                    ctx.set_line_width(if snapped { 2.6 } else { 2.0 });
                    let dash = js_sys::Array::of2(&6.0.into(), &5.0.into());
                    let _ = ctx.set_line_dash(&dash);
                    ctx.begin_path();
                    ctx.move_to(x1, y1);
                    ctx.line_to(x2, y2);
                    ctx.stroke();

                    // Arrowhead toward target
                    let _ = ctx.set_line_dash(&js_sys::Array::new());
                    let angle = (y2 - y1).atan2(x2 - x1);
                    let head_len = 10.0;
                    ctx.set_fill_style_str(wire_color);
                    ctx.begin_path();
                    ctx.move_to(x2, y2);
                    ctx.line_to(
                        x2 - head_len * (angle - 0.42).cos(),
                        y2 - head_len * (angle - 0.42).sin(),
                    );
                    ctx.line_to(
                        x2 - head_len * (angle + 0.42).cos(),
                        y2 - head_len * (angle + 0.42).sin(),
                    );
                    ctx.close_path();
                    ctx.fill();
                    ctx.restore();
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn use_force_graph(
        canvas_id: String,
        snapshot: KnowledgeGraphSnapshot,
        filter: GraphFilter,
        color_mode: ColorMode,
        is_dark: bool,
        is_cyberpunk: bool,
        reduced_motion: bool,
        fit_trigger: u64,
        reheat_trigger: u64,
        connect_mode: bool,
        zoom_req: (u64, f64),
        focus_req: (u64, Option<Uuid>),
        pin_req: (u64, Option<(Uuid, bool)>),
        on_select: EventHandler<Option<GraphNode>>,
        on_hover: Option<EventHandler<Option<GraphNode>>>,
        on_double_click: Option<EventHandler<GraphNode>>,
        on_zoom_change: Option<EventHandler<u32>>,
        on_connect: Option<EventHandler<(GraphNode, GraphNode)>>,
        on_delete_key: Option<EventHandler<GraphNode>>,
    ) {
        let controller: Signal<Option<Rc<RefCell<CanvasGraphController>>>> = use_signal(|| None);
        let mut last_snap_sig: Signal<u64> = use_signal(|| 0);
        let mut last_fit: Signal<u64> = use_signal(|| 0);
        let mut last_reheat: Signal<u64> = use_signal(|| 0);
        let mut last_zoom_tick: Signal<u64> = use_signal(|| 0);
        let mut last_focus_tick: Signal<u64> = use_signal(|| 0);
        let mut last_pin_tick: Signal<u64> = use_signal(|| 0);

        // Immediately sync reactive props into the canvas controller on every render
        if let Some(ctrl) = controller.read().as_ref() {
            let mut c = ctrl.borrow_mut();
            let snap_key = snapshot_fingerprint(&snapshot);
            if *last_snap_sig.peek() != snap_key {
                let prev_had_nodes = !c.engine.nodes.is_empty();
                last_snap_sig.set(snap_key);
                c.engine.load_snapshot(&snapshot);
                c.connect_source = None;
                c.connect_via_drag = false;
                for _ in 0..55 {
                    c.engine.step();
                }
                if !prev_had_nodes {
                    c.engine.fit_to_view();
                    c.emit_zoom(&on_zoom_change);
                }
            }
            c.color_mode = color_mode;
            c.is_dark = is_dark;
            c.is_cyberpunk = is_cyberpunk;
            c.reduced_motion = reduced_motion;
            if c.connect_mode != connect_mode {
                c.connect_mode = connect_mode;
                if !connect_mode {
                    c.connect_source = None;
                    c.connect_via_drag = false;
                }
            }
            c.engine.apply_filter(&filter);

            if fit_trigger != *last_fit.peek() {
                last_fit.set(fit_trigger);
                c.engine.fit_to_view();
                c.emit_zoom(&on_zoom_change);
            }
            if reheat_trigger != *last_reheat.peek() {
                last_reheat.set(reheat_trigger);
                c.engine.reheat();
            }
            if zoom_req.0 != *last_zoom_tick.peek() {
                last_zoom_tick.set(zoom_req.0);
                let cx = c.engine.viewport.width * 0.5;
                let cy = c.engine.viewport.height * 0.5;
                c.engine.viewport.zoom_at(cx, cy, zoom_req.1);
                c.emit_zoom(&on_zoom_change);
            }
            if focus_req.0 != *last_focus_tick.peek() {
                last_focus_tick.set(focus_req.0);
                if let Some(nid) = focus_req.1 {
                    let _ = c.engine.focus_node(nid);
                    c.emit_zoom(&on_zoom_change);
                }
            }
            if pin_req.0 != *last_pin_tick.peek() {
                last_pin_tick.set(pin_req.0);
                if let Some((nid, pinned)) = pin_req.1 {
                    c.engine.set_node_pinned(nid, pinned);
                }
            }
        }

        let mut ctrl_init = controller;
        let id_init = canvas_id.clone();
        let snap_init = snapshot.clone();
        let filter_init = filter.clone();
        let zoom_cb_init = on_zoom_change;
        use_effect(move || {
            if ctrl_init.read().is_some() {
                return;
            }
            let Some(window) = web_sys::window() else {
                return;
            };
            let Some(document) = window.document() else {
                return;
            };
            let Some(el) = document.get_element_by_id(&id_init) else {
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

            let ctrl = Rc::new(RefCell::new(CanvasGraphController::new(
                color_mode,
                is_dark,
                is_cyberpunk,
                reduced_motion,
                connect_mode,
            )));
            {
                let mut c = ctrl.borrow_mut();
                c.sync_canvas_size(&canvas);
                c.engine.load_snapshot(&snap_init);
                c.engine.apply_filter(&filter_init);
                for _ in 0..80 {
                    c.engine.step();
                }
                c.engine.fit_to_view();
                c.emit_zoom(&zoom_cb_init);
                c.draw(&ctx);
            }
            last_snap_sig.set(snapshot_fingerprint(&snap_init));
            ctrl_init.set(Some(ctrl.clone()));

            // Mouse down: visual connect wire (Connect Mode or Shift+Drag), node drag, or canvas pan
            let c_down = ctrl.clone();
            let cv_down = canvas.clone();
            let on_down = Closure::<dyn FnMut(MouseEvent)>::new(move |evt: MouseEvent| {
                let _ = cv_down.focus();
                let rect = cv_down.get_bounding_client_rect();
                let sx = f64::from(evt.client_x()) - rect.left();
                let sy = f64::from(evt.client_y()) - rect.top();
                let mut c = c_down.borrow_mut();
                c.last_mx = sx;
                c.last_my = sy;
                c.drag_moved = false;

                let hit = c.engine.hit_test_screen(sx, sy);

                // Visual connect via Connect Mode OR Shift+Drag from any node
                if c.connect_mode || evt.shift_key() {
                    if let Some(target_idx) = hit {
                        if let Some(src_idx) = c.connect_source {
                            if src_idx != target_idx {
                                let pair = (
                                    c.engine.nodes[src_idx].node.clone(),
                                    c.engine.nodes[target_idx].node.clone(),
                                );
                                c.connect_source = None;
                                c.connect_via_drag = false;
                                drop(c);
                                if let Some(cb) = on_connect.as_ref() {
                                    cb.call(pair);
                                }
                                return;
                            }
                            c.connect_source = None;
                            c.connect_via_drag = false;
                        } else {
                            c.connect_source = Some(target_idx);
                            c.connect_via_drag = true;
                        }
                    } else {
                        c.connect_source = None;
                        c.connect_via_drag = false;
                        c.panning = true;
                    }
                    return;
                }

                if let Some(hit_idx) = hit {
                    c.engine.dragged = Some(hit_idx);
                    c.engine.reheat();
                } else {
                    c.panning = true;
                }
            });
            let _ = canvas
                .add_event_listener_with_callback("mousedown", on_down.as_ref().unchecked_ref());
            on_down.forget();

            // Mouse move: drag node, pan, rubber-band wire target, or hover hit-test
            let c_move = ctrl.clone();
            let cv_move = canvas.clone();
            let on_move = Closure::<dyn FnMut(MouseEvent)>::new(move |evt: MouseEvent| {
                let rect = cv_move.get_bounding_client_rect();
                let sx = f64::from(evt.client_x()) - rect.left();
                let sy = f64::from(evt.client_y()) - rect.top();
                let mut c = c_move.borrow_mut();
                let dx = sx - c.last_mx;
                let dy = sy - c.last_my;
                if dx.abs() > 2.0 || dy.abs() > 2.0 {
                    c.drag_moved = true;
                }
                c.last_mx = sx;
                c.last_my = sy;

                if let Some(idx) = c.engine.dragged {
                    let (wx, wy) = c.engine.viewport.screen_to_world(sx, sy);
                    let eng = &mut c.engine;
                    eng.nodes[idx].x = wx;
                    eng.nodes[idx].y = wy;
                    eng.spatial.rebuild(&eng.nodes);
                    eng.alpha = eng.alpha.max(0.35);
                } else if c.panning {
                    let zoom = c.engine.viewport.zoom;
                    c.engine.viewport.pan_x += dx / zoom;
                    c.engine.viewport.pan_y += dy / zoom;
                } else {
                    let hit = c.engine.hit_test_screen(sx, sy);
                    c.engine.hovered = hit;
                    if hit != c.last_reported_hover {
                        c.last_reported_hover = hit;
                        if let Some(cb) = on_hover.as_ref() {
                            let hovered_node = hit.map(|i| c.engine.nodes[i].node.clone());
                            cb.call(hovered_node);
                        }
                    }
                }
            });
            let _ = canvas
                .add_event_listener_with_callback("mousemove", on_move.as_ref().unchecked_ref());
            on_move.forget();

            // Mouse up: complete drag-connect, click selection, or release drag/pan
            let c_up = ctrl.clone();
            let cv_up = canvas.clone();
            let on_up = Closure::<dyn FnMut(MouseEvent)>::new(move |evt: MouseEvent| {
                let rect = cv_up.get_bounding_client_rect();
                let sx = f64::from(evt.client_x()) - rect.left();
                let sy = f64::from(evt.client_y()) - rect.top();
                let mut c = c_up.borrow_mut();
                let was_click = !c.drag_moved;
                c.engine.dragged = None;
                c.panning = false;

                // Complete drag-to-connect if user dragged from source node to another node
                if let Some(src_idx) = c.connect_source {
                    if c.connect_via_drag && !was_click {
                        let hit = c.engine.hit_test_screen(sx, sy);
                        c.connect_via_drag = false;
                        if let Some(tgt_idx) = hit {
                            if tgt_idx != src_idx {
                                let pair = (
                                    c.engine.nodes[src_idx].node.clone(),
                                    c.engine.nodes[tgt_idx].node.clone(),
                                );
                                c.connect_source = None;
                                drop(c);
                                if let Some(cb) = on_connect.as_ref() {
                                    cb.call(pair);
                                }
                                return;
                            }
                        }
                        if !c.connect_mode {
                            c.connect_source = None;
                        }
                    } else {
                        c.connect_via_drag = false;
                    }
                    return;
                }

                if was_click {
                    let hit = c.engine.hit_test_screen(sx, sy);
                    c.engine.selected = hit;
                    let selected_node = hit.map(|idx| c.engine.nodes[idx].node.clone());
                    on_select.call(selected_node);
                }
            });
            let _ =
                canvas.add_event_listener_with_callback("mouseup", on_up.as_ref().unchecked_ref());
            on_up.forget();

            // Keyboard listener on canvas: Esc cancels wire, Delete/Backspace deletes selected node
            let c_key = ctrl.clone();
            let on_key = Closure::<dyn FnMut(KeyboardEvent)>::new(move |evt: KeyboardEvent| {
                let key = evt.key();
                let mut c = c_key.borrow_mut();
                if key == "Escape" && c.connect_source.is_some() {
                    evt.prevent_default();
                    c.connect_source = None;
                    c.connect_via_drag = false;
                } else if (key == "Delete" || key == "Backspace") && c.engine.selected.is_some() {
                    if let Some(sel_idx) = c.engine.selected {
                        if let Some(item) = c.engine.nodes.get(sel_idx) {
                            let node = item.node.clone();
                            evt.prevent_default();
                            drop(c);
                            if let Some(cb) = on_delete_key.as_ref() {
                                cb.call(node);
                            }
                        }
                    }
                }
            });
            let _ =
                canvas.add_event_listener_with_callback("keydown", on_key.as_ref().unchecked_ref());
            on_key.forget();

            // Double click: open note editor directly
            let c_dbl = ctrl.clone();
            let cv_dbl = canvas.clone();
            let on_dbl = Closure::<dyn FnMut(MouseEvent)>::new(move |evt: MouseEvent| {
                let rect = cv_dbl.get_bounding_client_rect();
                let sx = f64::from(evt.client_x()) - rect.left();
                let sy = f64::from(evt.client_y()) - rect.top();
                let c = c_dbl.borrow();
                if let Some(hit) = c.engine.hit_test_screen(sx, sy) {
                    if let Some(cb) = on_double_click.as_ref() {
                        cb.call(c.engine.nodes[hit].node.clone());
                    }
                }
            });
            let _ = canvas
                .add_event_listener_with_callback("dblclick", on_dbl.as_ref().unchecked_ref());
            on_dbl.forget();

            // Mouse leave
            let c_leave = ctrl.clone();
            let on_leave = Closure::<dyn FnMut(MouseEvent)>::new(move |_| {
                let mut c = c_leave.borrow_mut();
                c.engine.hovered = None;
                c.engine.dragged = None;
                c.panning = false;
                if c.last_reported_hover.is_some() {
                    c.last_reported_hover = None;
                    if let Some(cb) = on_hover.as_ref() {
                        cb.call(None);
                    }
                }
            });
            let _ = canvas
                .add_event_listener_with_callback("mouseleave", on_leave.as_ref().unchecked_ref());
            on_leave.forget();

            // Wheel zoom centered at pointer
            let c_wheel = ctrl.clone();
            let cv_wheel = canvas.clone();
            let on_wheel = Closure::<dyn FnMut(WheelEvent)>::new(move |evt: WheelEvent| {
                evt.prevent_default();
                let rect = cv_wheel.get_bounding_client_rect();
                let sx = f64::from(evt.client_x()) - rect.left();
                let sy = f64::from(evt.client_y()) - rect.top();
                let factor = if evt.delta_y() < 0.0 { 1.12 } else { 0.89 };
                let mut c = c_wheel.borrow_mut();
                c.engine.viewport.zoom_at(sx, sy, factor);
                c.emit_zoom(&zoom_cb_init);
            });
            let _ =
                canvas.add_event_listener_with_callback("wheel", on_wheel.as_ref().unchecked_ref());
            on_wheel.forget();

            // Animation loop
            type RafSlot = Rc<RefCell<Option<Closure<dyn FnMut()>>>>;
            let f: RafSlot = Rc::new(RefCell::new(None));
            let g = f.clone();
            let c_anim = ctrl.clone();
            let cv_anim = canvas.clone();
            let win_anim = window.clone();
            *g.borrow_mut() = Some(Closure::new(move || {
                {
                    let mut c = c_anim.borrow_mut();
                    c.sync_canvas_size(&cv_anim);
                    if !c.reduced_motion {
                        c.engine.step();
                    }
                    c.draw(&ctx);
                }
                if let Some(cb) = f.borrow().as_ref() {
                    let _ = win_anim.request_animation_frame(cb.as_ref().unchecked_ref());
                }
            }));
            if let Some(cb) = g.borrow().as_ref() {
                let _ = window.request_animation_frame(cb.as_ref().unchecked_ref());
            };
        });
    }
}
