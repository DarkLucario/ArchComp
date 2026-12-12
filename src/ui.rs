use super::*;


impl eframe::App for ArcBox {
    fn clear_color(&self, _v: &egui::Visuals) -> [f32; 4] {
        themed(&self.s).bg.to_normalized_gamma_f32()
    }

    fn raw_input_hook(&mut self, ctx: &egui::Context, raw: &mut egui::RawInput) {
        let mut back = false;
        let typing = ctx.egui_wants_keyboard_input();
        let mut pads = vec![];
        let mut held = self.held;
        let mut touched = false;
        raw.events.retain(|e| match e {
            egui::Event::Key {key:Key::Escape,pressed,..} if self.back_armed.map(|t|t.elapsed()<Duration::from_secs(2)).unwrap_or(false) => {back|=*pressed;false},
            egui::Event::WindowFocused(false) => { self.y_held = false; held = None; true }
            egui::Event::Key { key: Key::BrowserBack, pressed, .. } => {
                back |= *pressed;
                false
            }
            // B button (Escape): back, unless a text field should get it to close the keyboard

            egui::Event::Key { key: k @ (Key::ArrowUp | Key::ArrowDown | Key::Enter), pressed: true, .. } if typing && self.search.is_some() && self.screen == Screen::Browser && matches!(self.dialog, Dialog::None) => {
                ctx.memory_mut(|m| {
                    if let Some(f) = m.focused() {
                        m.surrender_focus(f);
                    }
                });
                nav_set_active(true);
                self.focus_side = false; self.focus_chips = false;
                self.focus_bar = true;
                self.bar_idx = 2;
                if *k == Key::ArrowUp {
                    pads.push(Pad::Up);
                } else if *k == Key::ArrowDown {
                    self.focus_bar = false;
                    self.cursor = 0;
                }
                false
            }
            egui::Event::Key {key,pressed,..} if self.screen==Screen::Viewer && matches!(self.viewer,Some(Viewer::Text{..})) && matches!(key,Key::F6|Key::F7|Key::F8|Key::F9|Key::F10|Key::Escape) => {
                if *pressed && !self.is_repeat(*key) {if let Some(p)=pad_for(*key).and_then(|p|PAD_ACTIONS.iter().position(|a|*a==p).and_then(|k|PAD_ACTIONS.get(self.s.bindings[k] as usize).copied())) {pads.push(p);held=Some((p,Instant::now(),Instant::now()));}}
                if !*pressed {self.keys_seen.remove(key);held=None;} false
            }
            egui::Event::Key { key, pressed, .. } if !typing => match pad_for(*key).and_then(|p|PAD_ACTIONS.iter().position(|a|*a==p).and_then(|k|PAD_ACTIONS.get(self.s.bindings[k] as usize).copied())) {
                // A: tap fires on release; holding it opens the item menu (see ui())
                Some(Pad::A) => {
                    // Android repeats a held button as new "pressed" events; only the first counts
                    let immediate=self.screen!=Screen::Browser || !matches!(self.dialog,Dialog::None) || self.focus_bar || self.focus_side || self.focus_chips;
                    let fresh = *pressed && !self.is_repeat(*key);
                    if immediate {if fresh {pads.push(Pad::A);} if !*pressed {self.keys_seen.remove(key);}self.a_down=None;return false;}
                    if fresh {
                        self.a_down = Some(Instant::now());
                        self.a_fired = false;
                        // wake the UI when the hold time is reached, even with no other input
                        ctx.request_repaint_after(Duration::from_millis(A_HOLD_MS + 20));
                    } else if !*pressed {
                        self.keys_seen.remove(key);
                        if self.a_down.is_some() && !self.a_fired {
                            pads.push(Pad::A);
                        }
                        self.a_down = None;
                    }
                    false
                }
                Some(Pad::Y) => {
                    if *pressed && !self.y_held { pads.push(Pad::Y); }
                    self.y_held = *pressed;
                    false
                }
                Some(p) => {
                    let fresh = *pressed && !self.is_repeat(*key);
                    if !*pressed {
                        self.keys_seen.remove(key);
                    }
                    if fresh {
                        pads.push(p);
                        if matches!(p, Pad::Up | Pad::Down | Pad::L1 | Pad::R1 | Pad::SUp | Pad::SDown | Pad::SLeft | Pad::SRight | Pad::LUp | Pad::LDown | Pad::LLeft | Pad::LRight) {
                            let now = Instant::now();
                            held = Some((p, now, now));
                            self.stick_acc = 0.0;
                        }
                    } else if !*pressed && held.map(|h| h.0 == p).unwrap_or(false) {
                        held = None;
                    }
                    false
                }
                None => pad_for(*key).is_none(),
            },
            egui::Event::PointerButton { pressed: true, .. } | egui::Event::Touch { phase: egui::TouchPhase::Start, .. } => {
                touched = true;
                true
            }
            _ => true,
        });
        if touched {
            nav_set_active(false);
            held = None;
            self.focus_bar = false;
            self.focus_chips = false;
        }
        self.held = held;
        self.pads.extend(pads);
        if back {
            nav_set_active(!touched && nav_active());
            self.handle_back();
        }
    }

    fn ui(&mut self, ui: &mut Ui, _f: &mut eframe::Frame) {
        self.ui_main(ui);
    }
}

impl ArcBox {
    /// True when a "pressed" event is the system's auto-repeat of a key that is already down.
    /// (egui only marks repeats after the input hook, so we track it here.) A key not seen
    /// for over a second counts as a new press, in case a release was lost.
    pub(super) fn is_repeat(&mut self, key: Key) -> bool {
        let now = Instant::now();
        let rep = self.keys_seen.get(&key).map(|t| now.duration_since(*t) < Duration::from_millis(1000)).unwrap_or(false);
        self.keys_seen.insert(key, now);
        rep
    }

    fn ui_main(&mut self, ui: &mut Ui) {
        ui.set_opacity(1.0);
        ui.painter().rect_filled(ui.max_rect(),0.0,themed(&self.s).bg);
        let scene = (self.screen, self.settings_page);
        if scene != self.last_scene {self.a_down=None;self.held=None;self.last_scene=scene;}
        self.poll();
        platform::set_drop_target(if self.screen==Screen::Browser && matches!(self.dialog,Dialog::None) {self.fs_dir()}else{None});
        if self.running.is_none(){if let Some(drop)=platform::take_drop(){self.run("Receiving files","Copying dropped files",true,move|p|platform::import_drop(drop,p).map(|s|(s,None)));}}
        {let mut colors=icons::FILE_COLORS.lock().unwrap();for k in 0..6 {let index=self.s.file_colors[if k==5{3}else{k}];colors[k]=if index==9 {0x1000000}else{COLOR_VALUES[if index>9{index as usize-1}else{index as usize}]};}}
        let t = themed(&self.s);
        let ctx = ui.ctx().clone();
        let style_key=(self.s.theme,self.s.bar_color,self.s.animations,self.s.fast_scroll);
        if self.style_key!=Some(style_key) {
            self.style_key=Some(style_key);
            let mut style = (*ctx.global_style()).clone();
            style.visuals = if t.dark { egui::Visuals::dark() } else { egui::Visuals::light() };
            style.visuals.selection.bg_fill = t.accent.gamma_multiply(0.45);
            style.visuals.selection.stroke = Stroke::new(1.5, t.text);
            style.visuals.text_cursor.stroke = Stroke::new(2.0, t.accent);
            style.visuals.window_fill = t.dialog;
            style.visuals.panel_fill = t.bg;
            style.visuals.widgets.inactive.weak_bg_fill = t.dialog;
            style.visuals.widgets.inactive.bg_stroke = Stroke::new(1.0, t.divider);
            style.visuals.widgets.inactive.bg_fill=t.dialog;
            style.visuals.widgets.hovered.weak_bg_fill=t.pressc;
            style.visuals.widgets.hovered.bg_fill=t.pressc;
            style.visuals.widgets.hovered.bg_stroke=Stroke::new(1.0,t.divider);
            style.visuals.widgets.active.weak_bg_fill=t.pressc;
            style.visuals.widgets.active.bg_fill=t.pressc;
            style.visuals.widgets.active.bg_stroke=Stroke::new(1.0,t.accent);
            style.spacing.scroll.floating = true;
            style.animation_time = if self.s.animations { 0.08 } else { 0.0 };
            style.spacing.scroll.bar_width = if self.s.fast_scroll { 12.0 } else { 0.0 };
            style.spacing.interact_size.y = 40.0;
            style.interaction.selectable_labels = false;
            ctx.set_global_style(style);
        }
        // keep the UI below the status bar and above the navigation bar
        if self.insets_at.map(|t| t.elapsed() > Duration::from_millis(700)).unwrap_or(true) {
            platform::set_system_bars_hidden(self.s.sbar == 1);
            self.insets_at = Some(Instant::now());
            let mut v = platform::insets().unwrap_or((0.0, 0.0, 0.0, 0.0));
            if let Some(c) = content_insets() {
                v = (v.0.max(c.0), v.1.max(c.1), v.2.max(c.2), v.3.max(c.3));
            }
            let ppp = ctx.pixels_per_point();
            self.insets = (v.0 / ppp, v.1 / ppp, v.2 / ppp, v.3 / ppp);
        }
        let (mut il, mut it, mut ir, mut ib) = self.insets;
        if self.s.sbar == 1 {
            il = 0.0; it = 0.0; ir = 0.0; ib = 0.0;
        }
        self.top_inset = it;
        if it > 0.5 {
            egui::Panel::top("sys_top").exact_size(it).resizable(false).show_separator_line(false).frame(egui::Frame::new().fill(t.bar)).show(ui, |_| {});
        }
        if ib > 0.5 {
            egui::Panel::bottom("sys_bottom").exact_size(ib).resizable(false).show_separator_line(false).frame(egui::Frame::new().fill(t.sysnav)).show(ui, |_| {});
        }
        if il > 0.5 {
            egui::Panel::left("sys_left").exact_size(il).resizable(false).show_separator_line(false).frame(egui::Frame::new().fill(t.sysnav)).show(ui, |_| {});
        }
        if ir > 0.5 {
            egui::Panel::right("sys_right").exact_size(ir).resizable(false).show_separator_line(false).frame(egui::Frame::new().fill(t.sysnav)).show(ui, |_| {});
        }
        if !self.perm_ok && self.screen != Screen::Saf && self.screen != Screen::Settings {
            if self.perm_checked.elapsed() > Duration::from_millis(800) {
                self.perm_ok = platform::has_storage_access();
                self.perm_checked = Instant::now();
                if self.perm_ok {
                    self.refresh();
                }
            }
            ctx.request_repaint_after(Duration::from_millis(800));
            for p in std::mem::take(&mut self.pads) {
                nav_pad(p);
            }
            nav_begin("perm");
            self.permission_screen(ui, &t);
            nav_end();
            return;
        }
        if let Some(t0) = self.a_down {
            if !self.a_fired && t0.elapsed() >= Duration::from_millis(A_HOLD_MS) && !self.focus_bar {
                self.a_fired = true;
                self.pads.push(Pad::AHold);
            } else if !self.a_fired {
                ctx.request_repaint_after(Duration::from_millis(40));
            }
        }
        // auto-repeat for held D-pad / shoulder buttons
        if let Some((p, start, last)) = self.held {
            let now = Instant::now();
            if matches!(self.viewer,Some(Viewer::Text{..})) && self.screen==Screen::Viewer {
                if now.duration_since(start)>Duration::from_millis(260) && now.duration_since(last)>Duration::from_millis(65){self.pads.push(p);self.held=Some((p,start,now));}ctx.request_repaint_after(Duration::from_millis(25));
            } else if matches!(p, Pad::SUp | Pad::SDown) {
                // thumbstick: speed follows how far it is pushed and keeps accelerating
                let held_for = now.duration_since(start).as_secs_f32();
                if held_for > 0.12 {
                    let push = ((stick_mag() - 0.5) / 0.5).clamp(0.0, 1.0);
                    let rate = (14.0 + 46.0 * push) * (1.0 + (held_for - 0.12).min(1.5) * 2.0);
                    let dt = now.duration_since(last).as_secs_f32().min(0.1);
                    self.stick_acc += rate * dt;
                    let n = (self.stick_acc.floor() as usize).min(60);
                    self.stick_acc -= n as f32;
                    for _ in 0..n {
                        self.pads.push(p);
                    }
                }
                self.held = Some((p, start, now));
                ctx.request_repaint_after(Duration::from_millis(16));
            } else {
                if now.duration_since(start) > Duration::from_millis(380) && now.duration_since(last) > Duration::from_millis(if matches!(p, Pad::L1 | Pad::R1) { 160 } else { 65 }) {
                    self.pads.push(p);
                    self.held = Some((p, start, now));
                }
                ctx.request_repaint_after(Duration::from_millis(30));
            }
        }
        let pads = std::mem::take(&mut self.pads);
        for p in pads {
            self.on_pad(p);
        }
        nav_begin(&self.nav_scope());
        match self.screen {
            Screen::Browser => self.browser(ui, &t),
            Screen::Settings => self.settings_screen(ui, &t),
            Screen::Viewer => self.viewer_screen(ui, &t),
            Screen::Saf if self.browsing_drive() => self.drive_browser(ui, &t),
            Screen::Saf => self.saf_screen(ui,&t),
        }
        if self.screen == Screen::Browser || self.screen == Screen::Saf {
            self.dialogs(&ctx, &t);
        }
        self.progress(&ctx, &t);
        self.toast_ui(&ctx, &t);
        nav_end();
    }
}

impl ArcBox {
    pub(super) fn permission_screen(&mut self, ui: &mut Ui, t: &Theme) {
        egui::CentralPanel::default().frame(egui::Frame::new().fill(t.bg)).show(ui, |ui| {
            let r = ui.max_rect();
            let w = (r.width() - 48.0).min(420.0);
            let c = r.center();
            let p = ui.painter().clone();
            icons::file_icon(&p, Rect::from_center_size(c - vec2(0.0, 120.0), vec2(72.0, 72.0)), FileIcon::Archive, "", t.folder, t.dark);
            let g = layout(&p, "File access needed", 21.0, t.text, w, 1);
            p.galley(pos2(c.x - g.size().x / 2.0, c.y - 60.0), g, t.text);
            let body = "ArchComp needs \"All files access\" to browse your storage, open archives and save extracted files. Tap the button below, then turn on access for ArchComp.";
            let mut job = LayoutJob::single_section(body.to_string(), TextFormat { font_id: FontId::proportional(15.0), color: t.sub, ..Default::default() });
            job.wrap.max_width = w;
            job.halign = egui::Align::Center;
            let g = p.layout_job(job);
            p.galley(pos2(c.x, c.y - 24.0), g, t.sub);
            let br = Rect::from_center_size(c + vec2(0.0, 80.0), vec2(200.0, 46.0));
            let resp = ui.interact(br, Id::new("grant"), Sense::click());
            p.rect_filled(br, 4.0, if resp.is_pointer_button_down_on() { t.accent.gamma_multiply(0.8) } else { t.accent });
            p.text(br.center(), Align2::CENTER_CENTER, "GRANT ACCESS", FontId::proportional(15.0), Color32::WHITE);
            let hit = nav_item(ui, br.expand(3.0));
            if resp.clicked() || hit.activate {
                platform::request_storage_access();
            }
            let choose=Rect::from_center_size(c+vec2(0.0,140.0),vec2(250.0,44.0));
            let response=ui.interact(choose,Id::new("saf-grant"),Sense::click());
            p.text(choose.center(),Align2::CENTER_CENTER,"CHOOSE A FOLDER INSTEAD",FontId::proportional(14.0),t.accent);
            if response.clicked()||nav_item(ui,choose).activate{if let Err(e)=platform::saf_pick_folder(){self.toast(e);}}

        });
    }

    // ------------------------------------------------------------ browser
    pub(super) fn browser(&mut self, ui: &mut Ui, t: &Theme) {
        let full = ui.ctx().content_rect();
        if let Some(pos)=ui.ctx().input(|i|if i.pointer.any_pressed(){i.pointer.interact_pos()}else{None}){
            if self.places_rect().contains(pos){if self.s.touch_expand_places && self.places_collapsed(){self.places_pinned=true;self.places_opening=true;}}
            else {self.places_pinned=false;}
        }
        if self.places_opening && !ui.ctx().input(|i|i.pointer.any_down()||i.pointer.any_released()){self.places_opening=false;}
        let wide = full.width() >= 560.0 && full.width() > full.height();
        self.layout_side = self.s.side_panel;
        self.layout_two = wide && self.s.two_panes && full.width() >= 600.0;
        if self.layout_two {
            self.ensure_other();
        } else if self.active_right {
            self.swap_panes();
        }
        if !self.layout_side {
            self.focus_side = false;
        }
        if self.s.background > 0 && self.background_tex.is_none() {
            if let Ok(img) = viewers::decode(Path::new(&self.s.background_path), 2048) { self.background_tex = Some(self.ctx.load_texture("background", img, egui::TextureOptions::LINEAR)); }
        }
        *BACKGROUND_TEX.lock().unwrap() = self.background_tex.as_ref().map(|t| (t.id(), t.size_vec2()));
        self.pump_search();
        let bar_h = self.s.toolbar_size as f32;
        let paste_bar = self.s.interactive_paste && self.clip.is_some() && !self.multi;
        let bar = edge_panel(self.s.toolbar_edge, "bar").exact_size(bar_h).resizable(false).frame(egui::Frame::new().fill(t.bar)).show(ui, |ui| self.toolbar(ui, t));
        if paste_bar { self.browser_paste_bar(ui, t); }
        self.bar_rect = bar.response.rect;
        if self.s.toolbar_edge >= 2 && self.search.is_some() {
            egui::Panel::top("pathbar").exact_size(54.0).frame(egui::Frame::new().fill(t.bar)).show(ui, |ui| self.vertical_path(ui, t));
        }
        if self.search.is_some() {
            edge_panel(if self.s.toolbar_edge < 2 { self.s.toolbar_edge } else { 0 }, "chipsbar").exact_size(52.0).resizable(false).frame(egui::Frame::new().fill(t.bar)).show(ui, |ui| self.chips_bar(ui, t));
        }
        self.browser_places(ui, t, full);
        let explorer_theme = window_theme(*t, self.s.explorer_window_color, false);
        let t = &explorer_theme;
        egui::CentralPanel::default().frame(egui::Frame::new().fill(t.bg)).show(ui, |ui| {
            let r = ui.max_rect();
            ui.painter().rect_filled(Rect::from_min_max(pos2(r.left(), r.bottom() - 3.0), r.max), 0.0, Color32::from_black_alpha(if t.dark { 50 } else { 18 }));
            let pad_list = matches!(self.dialog,Dialog::None) && nav_active() && !self.focus_side && !self.focus_bar && !self.focus_chips;
            let ensure = if self.scroll_pending { Some(self.cursor) } else { None };
            self.scroll_pending = false;
            if self.layout_two {
                let mid = r.left()+r.width()*self.s.pane_split as f32/100.0;
                let left = Rect::from_min_max(r.min, pos2(mid - 0.5, r.bottom()));
                let right = Rect::from_min_max(pos2(mid + 0.5, r.top()), r.max);
                ui.painter().line_segment([pos2(mid, r.top()), pos2(mid, r.bottom())], Stroke::new(1.0, t.divider));
                let (ra, ro) = if self.active_right { (right, left) } else { (left, right) };
                let d = ListDraw {
                    items: &self.items,
                    sel: &self.sel,
                    selection_keys: None,
                    multi: self.multi,
                    key: format!("A{}{}", self.loc.key(), if self.search.is_some() { "?search" } else { "" }),
                    loading: &self.loading,
                    list_error: &self.list_error,
                    s: &self.s,
                    tz: self.tz,
                    cursor: if pad_list { Some(self.cursor) } else { None },
                    header: Some((if self.search.is_some() { format!("Search: {}", loc_title(&self.loc)) } else { loc_title(&self.loc) }, true)),
                    ensure,
                    center: self.center_pending,
                    prev_offset: self.list_offset,
                    prev_view_h: self.list_view_h,
                    dir: match &self.loc { Loc::Fs(p) => Some(p.clone()), _ => None },
                    archive_inner: match &self.loc { Loc::Arc { inner, .. } => inner.clone(), _ => String::new() },
                    archive: self.arc.as_ref(),
                    apk: &self.apk_cache,
                    thumbs: &self.thumbs,
                };
                let oa = draw_list(ui, ra, t, &d, "pa");
                let o = self.other.as_ref().unwrap();
                let d2 = ListDraw {
                    items: &o.items,
                    sel: &o.sel,
                    selection_keys: None,
                    multi: o.multi,
                    key: format!("B{}", o.loc.key()),
                    loading: &o.loading,
                    list_error: &o.list_error,
                    s: &self.s,
                    tz: self.tz,
                    cursor: None,
                    header: Some((loc_title(&o.loc), false)),
                    ensure: None,
                    center: false,
                    prev_offset: o.list_offset,
                    prev_view_h: o.list_view_h,
                    dir: match &o.loc { Loc::Fs(p) => Some(p.clone()), _ => None },
                    archive_inner: match &o.loc { Loc::Arc { inner, .. } => inner.clone(), _ => String::new() },
                    archive: o.arc.as_ref(),
                    apk: &self.apk_cache,
                    thumbs: &self.thumbs,
                };
                let oo = draw_list(ui, ro, t, &d2, "pb");
                self.request_apks(&oo.need_apk);
                self.request_thumbs(&oo.need_thumb);
                self.apply_list_out(oa);
                if let Some(o) = self.other.as_mut() {
                    o.list_offset = oo.offset;
                    o.list_view_h = oo.view_h;
                }
                if oo.header_clicked || oo.tapped.is_some() || oo.long.is_some() || oo.drag.is_some() {
                    self.swap_panes();
                    self.focus_side = false;
                    if let Some(k)=oo.drag {self.drag_item(k);} else if let Some(k) = oo.tapped {
                        self.cursor = k;
                        if let Some(it) = self.items.get(k).cloned() {
                            self.tap_item(&it);
                        }
                    } else if let Some(k) = oo.long {
                        self.cursor = k;
                        self.long_press(k);
                    }
                }
            } else {
                let d = ListDraw {
                    items: &self.items,
                    sel: &self.sel,
                    selection_keys: None,
                    multi: self.multi,
                    key: format!("A{}{}", self.loc.key(), if self.search.is_some() { "?search" } else { "" }),
                    loading: &self.loading,
                    list_error: &self.list_error,
                    s: &self.s,
                    tz: self.tz,
                    cursor: if pad_list { Some(self.cursor) } else { None },
                    header: None,
                    ensure,
                    center: self.center_pending,
                    prev_offset: self.list_offset,
                    prev_view_h: self.list_view_h,
                    dir: match &self.loc { Loc::Fs(p) => Some(p.clone()), _ => None },
                    archive_inner: match &self.loc { Loc::Arc { inner, .. } => inner.clone(), _ => String::new() },
                    archive: self.arc.as_ref(),
                    apk: &self.apk_cache,
                    thumbs: &self.thumbs,
                };
                let oa = draw_list(ui, r, t, &d, "pa");
                self.apply_list_out(oa);
            }
            // FAB
            if let Some(se) = &self.search {
                let busy = se.results.lock().map(|r| !r.2).unwrap_or(false);
                let hint = if se.text.trim().is_empty() && se.chips == 0 {
                    Some(format!("Type a name or pick a file type to search in\n{}", se.root.display()))
                } else if !busy && self.items.is_empty() {
                    Some("No matching files".to_string())
                } else {
                    None
                };
                if let Some(h) = hint {
                    let mut job = LayoutJob::single_section(h, TextFormat { font_id: FontId::proportional(15.0), color: t.sub, ..Default::default() });
                    job.halign = egui::Align::Center;
                    job.wrap.max_width = r.width() - 40.0;
                    let g = ui.painter().layout_job(job);
                    ui.painter().galley(pos2(r.center().x, r.center().y - 20.0), g, t.sub);
                }
                if busy {
                    spinner(ui, pos2(r.right() - 26.0, r.top() + 22.0), 10.0, t.accent);
                }
            }
            if self.s.fab && matches!(self.loc, Loc::Fs(_)) && !self.multi && self.clip.is_none() && self.search.is_none() {
                let c = pos2(r.right() - 50.0, r.bottom() - 52.0);
                let fr = Rect::from_center_size(c, vec2(56.0, 56.0));
                let resp = ui.interact(fr, Id::new("fab"), Sense::click());
                let p = ui.painter();
                p.circle_filled(c + vec2(0.0, 3.0), 29.0, Color32::from_black_alpha(60));
                p.circle_filled(c, 28.0, (if resp.is_pointer_button_down_on() { t.accent.gamma_multiply(0.85) } else { t.accent }).gamma_multiply(if self.s.semi_fab { 0.6 } else { 1.0 }));
                icons::plus(p, c, 24.0, Color32::WHITE);
                if resp.clicked() {
                    self.open_fab_menu(r);
                }
            }
            // bottom bar for paste mode
            if self.clip.is_some() && matches!(self.loc, Loc::Fs(_)) {
                let br = Rect::from_min_max(pos2(r.left(), r.bottom() - 52.0), r.max);
                let p = ui.painter().clone();
                p.rect_filled(br, 0.0, t.bar);
                p.line_segment([br.left_top(), br.right_top()], Stroke::new(1.0, t.divider));
                let n = match self.clip.as_ref().unwrap() {
                    Clip::Fs { paths, cut } => format!("{} item(s) to {}", paths.len(), if *cut { "move" } else { "copy" }),
                    Clip::Arc { items, .. } => format!("{} item(s) to extract", items.len()),
                    Clip::Drive(clip) => format!("{} item(s) from Google Drive", clip.entries.len()),
                };
                text(&p, pos2(br.left() + 16.0, br.center().y - 9.0), &n, 15.0, t.bar_fg, br.width() - 220.0, false);
                let cancel = Rect::from_min_size(pos2(br.right() - 210.0, br.top() + 4.0), vec2(96.0, 44.0));
                let paste = Rect::from_min_size(pos2(br.right() - 108.0, br.top() + 4.0), vec2(100.0, 44.0));
                let rc = ui.interact(cancel, Id::new("clipx"), Sense::click());
                let rp = ui.interact(paste, Id::new("clipv"), Sense::click());
                p.text(cancel.center(), Align2::CENTER_CENTER, "CANCEL", FontId::proportional(14.5), t.sub);
                if rp.is_pointer_button_down_on() {
                    p.rect_filled(paste.shrink(2.0), 3.0, t.accent.gamma_multiply(0.2));
                }
                p.text(paste.center(), Align2::CENTER_CENTER, "PASTE HERE", FontId::proportional(14.5), t.accent);
                if rc.clicked() {
                    self.clip = None;
                } else if rp.clicked() {
                    self.paste_here();
                }
            }
        });
    }

    pub(super) fn request_apks(&mut self, need: &[String]) {
        for p in need {
            if !self.apk_cache.contains_key(p) && self.apk_req.insert(p.clone()) {
                let _ = self.apk_tx.send(p.clone());
            }
        }
    }

    pub(super) fn apply_list_out(&mut self, o: ListOut) {
        self.center_pending = false;
        let need = o.need_apk.clone();
        self.request_apks(&need);
        let need = o.need_thumb.clone();
        self.request_thumbs(&need);
        self.list_offset = o.offset;
        self.list_view_h = o.view_h;
        self.last_cols = o.cols.max(1);
        if let Some(k)=o.drag {self.drag_item(k);return;}
        if let Some(k) = o.long {
            self.cursor = k;
            self.focus_side = false;
            self.long_press(k);
        } else if let Some(k) = o.tapped {
            self.cursor = k;
            self.focus_side = false;
            if let Some(it) = self.items.get(k).cloned() {
                self.tap_item(&it);
            }
        }
        let _ = o.page;
    }

    pub(super) fn drag_item(&mut self,k:usize){
        let Some(item)=self.items.get(k) else{return;};if item.up||item.is_dir{return;}
        let names=if self.multi && self.sel.contains(&item.name){self.sel.iter().cloned().collect()}else{vec![item.name.clone()]};
        let paths=self.targets_paths(&names).into_iter().filter(|p|p.is_file()).map(|p|p.to_string_lossy().into_owned()).collect();
        if let Err(e)=platform::start_drag(paths){self.toast(e);}
    }
    pub(super) fn long_press(&mut self, k: usize) {
        let Some(it) = self.items.get(k).cloned() else { return };
        if it.up {
            return;
        }
        if self.multi {
            self.sel.insert(it.name.clone());
            let targets: Vec<String> = self.items.iter().filter(|i| self.sel.contains(&i.name)).map(|i| i.name.clone()).collect();
            self.sheet_for(targets);
        } else {
            self.sheet_for(vec![it.name.clone()]);
        }
    }

    pub(super) fn open_fab_menu(&mut self, r: Rect) {
        let mut acts = vec![(Act::NewFolder, true), (Act::NewFile, true), (Act::NewArchive, true)];
        if self.clip.is_some() {
            acts.push((Act::Paste, true));
        }
        self.dialog = Dialog::Menu { anchor: pos2(r.right() - 8.0, r.bottom() - 80.0 - 48.0 * acts.len() as f32), acts, nav: vec![] };
    }

    const PLACE_ROW_HEIGHT: f32 = 50.0;

    pub(super) fn places_reversed(&self)->bool{self.s.toolbar_edge==1 || self.s.storage_edge==1}
    pub(super) fn places_collapsed(&self)->bool {self.s.collapse_places && !self.places_pinned && !self.focus_side && !self.focus_bar && !self.focus_chips}
    pub(super) fn places_rect(&self)->Rect {self.ctx.data(|d|d.get_temp::<Rect>(Id::new("places_rect"))).unwrap_or(Rect::NOTHING)}
    pub(super) fn side_panel(&mut self, ui: &mut Ui, t: &Theme, places: Vec<(String, String, icons::FolderKind)>) {
        ui.ctx().data_mut(|d|d.insert_temp(Id::new("places_rect"),ui.max_rect()));
        let collapsed=self.places_collapsed();

        let cur = match &self.loc {
            Loc::Fs(p) => p.to_string_lossy().to_string(),
            Loc::Arc { file, .. } => file.parent().map(|p| p.to_string_lossy().to_string()).unwrap_or_default(),
        };
        let n = places.len();
        if self.side_cursor >= n {
            self.side_cursor = n.saturating_sub(1);
        }
        #[cfg(test)] let mut place_rows=Vec::new();
        let mut go: Option<String> = None;let panel_height=ui.max_rect().height();
        egui::ScrollArea::vertical().id_salt(("sidescroll", self.s.storage_edge)).stick_to_bottom(self.places_reversed()).auto_shrink(false).show(ui, |ui| {
            ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
            let w = ui.available_width();
            ui.add_space(if self.places_reversed(){(panel_height-places.len() as f32*Self::PLACE_ROW_HEIGHT).max(0.0)}else{0.0});
            let indices:Vec<usize>=if self.places_reversed(){(0..places.len()).rev().collect()}else{(0..places.len()).collect()};
            for k in indices {let (label,path,kind)=&places[k];
                let (r, resp) = ui.allocate_exact_size(vec2(w, Self::PLACE_ROW_HEIGHT), Sense::click());
                #[cfg(test)] place_rows.push((k,r));
                let _ = &cur;
                press(ui, &resp, r, t);
                icons::place_icon(ui.painter(), Rect::from_center_size(if collapsed {r.center()}else{pos2(r.left()+18.0,r.center().y)}, vec2(26.0,26.0)),*kind,t.folder);
                let tx = r.left() + 37.0;
                if !collapsed {
                text(ui.painter(), pos2(tx, r.top() + 5.0), label, 15.0, t.bar_fg, w - tx + r.left() - 6.0, false);
                let subtitle = if path == "saf:drive:root" { i18n::tr("My Drive") } else if path.starts_with("saf:") { i18n::tr("Android folder") } else { std::borrow::Cow::Borrowed(path.as_str()) };
                text_tail(ui.painter(), pos2(tx, r.top() + 27.0), subtitle.as_ref(), 13.0, t.sub2, w - tx + r.left() - 6.0);
                }
                if self.focus_side && !self.focus_bar && !self.focus_chips && matches!(self.dialog,Dialog::None) && nav_active() && self.side_cursor == k {
                    focus_fill(ui.painter(), r);
                    ui.scroll_to_rect(r, None);
                }
                if resp.clicked() && !self.places_opening {
                    go = Some(path.clone());
                }
            }

        });
        #[cfg(test)] self.ctx.data_mut(|d|d.insert_temp(Id::new("test-place-rows"),place_rows));
        if let Some(p) = go {
            self.go_place(p);
        }
    }

    pub(super) fn browser_paste_bar(&mut self, ui: &mut Ui, t: &Theme) {
            egui::Panel::bottom("pastebar").exact_size(44.0).resizable(false).show_separator_line(false).frame(egui::Frame::new().fill(t.dialog)).show(ui, |ui| {
                let r = ui.max_rect();
                let (n, cut) = match &self.clip {
                    Some(Clip::Fs { paths, cut }) => (paths.len(), *cut),
                    Some(Clip::Arc { items, .. }) => (items.len(), false),
                    Some(Clip::Drive(clip)) => (clip.entries.len(), clip.cut),
                    None => (0, false),
                };
                ui.painter().line_segment([r.left_top(), r.right_top()], Stroke::new(1.0, t.divider));
                text(ui.painter(), pos2(r.left() + 16.0, r.center().y - 9.0), &format!("{n} item(s) to {} — X or PASTE", if cut { "move" } else { "copy" }), 15.0, t.text, r.width() - 220.0, false);
                let pr = Rect::from_min_max(pos2(r.right() - 100.0, r.top()), r.right_bottom());
                let cr = Rect::from_min_max(pos2(r.right() - 200.0, r.top()), pos2(r.right() - 100.0, r.bottom()));
                let pres = ui.interact(pr, Id::new("pastego"), Sense::click());
                let cres = ui.interact(cr, Id::new("pastecancel"), Sense::click());
                press(ui, &pres, pr, t);
                press(ui, &cres, cr, t);
                ui.painter().text(pr.center(), Align2::CENTER_CENTER, "PASTE", FontId::proportional(15.0), t.accent);
                ui.painter().text(cr.center(), Align2::CENTER_CENTER, "CANCEL", FontId::proportional(15.0), t.accent);
                if pres.clicked() {
                    self.paste_here();
                }
                if cres.clicked() {
                    self.clip = None;
                }
            });
    }

    pub(super) fn browser_places(&mut self, ui: &mut Ui, t: &Theme, full: Rect) {
        if self.layout_side {
            let storage_theme = window_theme(*t, self.s.storage_window_color, true);
            let t = &storage_theme;
            let places = self.places();
            let collapsed = self.places_collapsed();
            let size = if self.s.storage_edge < 2 {
                let row = Self::PLACE_ROW_HEIGHT;
                let target = if collapsed { row } else { full.height() * self.s.places_height as f32 / 100.0 };
                let available = ui.available_height();
                let max_rows = ((available - row) / row).floor().max(1.0);
                // Fit whole rows while leaving room for the file pane.
                let visible_rows = (target / row).ceil().max(1.0).min(places.len() as f32).min(max_rows);
                (visible_rows * row).min(available)
            } else if collapsed {
                52.0
            } else {
                (full.width() * self.s.places_width as f32 / 100.0).max(90.0)
            };
            edge_panel(self.s.storage_edge, "side").exact_size(size).resizable(false)
                .show_separator_line(self.s.storage_edge >= 2)
                .frame(egui::Frame::new().fill(t.side)).show(ui, |ui| self.side_panel(ui, t, places));
        }
    }

    pub(super) fn go_place(&mut self, p: String) {
        if let Some(uri)=p.strip_prefix("saf:"){self.saf_enter(uri.to_owned());return;} 
        if self.in_drive() { self.close_search(); }
        self.screen = Screen::Browser;
        self.arc = None;
        self.multi = false;
        self.navigate(Loc::Fs(PathBuf::from(p)));
        self.cursor = 0;
    }

    pub(super) fn toolbar(&mut self, ui: &mut Ui, t: &Theme) {
        if self.s.toolbar_edge >= 2 { self.vertical_toolbar(ui, t); return; }
        let r = ui.max_rect();
        let p = ui.painter().clone();
        let fg = t.bar_fg;
        let cy = r.center().y;
        let mut x = r.right() - 4.0;
        let mut btn = |ui: &mut Ui, id: &str, g: Glyph| -> (egui::Response, Rect) {
            let b = Rect::from_center_size(pos2(x - 22.0, cy), vec2(44.0, 48.0));
            x -= 44.0;
            (icon_btn(ui, b, id, g, fg), b)
        };
        if self.multi {
            let fb = self.focus_bar && nav_active() && matches!(self.dialog,Dialog::None);
            let (bidx, bact) = (self.bar_idx, self.bar_act);
            self.bar_count = 4;
            self.bar_act = false;
            let slot = |ui: &Ui, i: usize, rect: Rect| -> bool {
                if fb && bidx == i {
                    focus_fill(ui.painter(), rect);
                    return bact;
                }
                false
            };
            let (more, mr) = btn(ui, "msel_more", icons::more);
            let (sel, sr) = btn(ui, "msel_sel", icons::multi);
            let in_arc = matches!(self.loc, Loc::Arc { .. });
            let (act, ar) = btn(ui, "msel_act", if self.in_drive() { icons::copy } else if in_arc { icons::extract } else { icons::compress });
            let more = MultiClick(more.clicked() | slot(ui, 3, mr));
            let sel = MultiClick(sel.clicked() | slot(ui, 2, sr));
            let act = MultiClick(act.clicked() | slot(ui, 1, ar));
            let left = Rect::from_center_size(pos2(r.left() + 28.0, cy), vec2(48.0, 48.0));
            if icon_btn(ui, left, "msel_x", icons::close, fg).clicked() | slot(ui, 0, left) {
                self.multi = false;
                self.new_archive_mode = false;
                self.sel.clear();
                self.clear_drive_selection();
            }
            let title = if self.new_archive_mode { "Select files to archive".to_string() } else { format!("{} selected", if self.in_drive() { self.drive_targets().len() } else { self.sel.len() }) };
            text(&p, pos2(r.left() + 64.0, cy - 11.0), &title, 18.0, fg, x - r.left() - 70.0, false);
            let targets = self.toolbar_targets();
            if act.clicked() {
                if targets.is_empty() && !in_arc {
                    self.toast("Select some files first".into());
                } else if self.in_drive() {
                    self.do_act(Act::Copy, targets.clone());
                } else if in_arc {
                    self.do_act(Act::ExtractDlg, targets.clone());
                } else {
                    self.new_archive_mode = false;
                    self.do_act(Act::CompressDlg, targets.clone());
                }
            }
            if sel.clicked() {
                self.dialog = Dialog::Menu { anchor: pos2(sr.right(), sr.top()), acts: vec![(Act::SelectAll, true), (Act::SelectInvert, true), (Act::SelectNone, true)], nav: vec![] };
            }
            if more.clicked() {
                if targets.is_empty() {
                    self.toast("Select some files first".into());
                } else {
                    let _ = mr;
                    self.sheet_for(targets);
                }
            }
            return;
        }
        let searching = self.search.is_some();
        // controller focus on the toolbar: slots left to right
        let fb = self.focus_bar && nav_active() && matches!(self.dialog,Dialog::None);
        let (bidx, bact) = (self.bar_idx, self.bar_act);
        let base = 2 + searching as usize;
        self.bar_count = base + 5;
        self.bar_act = false;
        let slot = |ui: &Ui, i: usize, rect: Rect| -> bool {
            if fb && bidx == i {
                focus_fill(ui.painter(), rect);
                return bact;
            }
            false
        };
        let (more, mr) = btn(ui, "more", icons::more);
        let (msel, msr) = btn(ui, "multi", icons::double_check);
        let (viewb, vr) = btn(ui, "view", icons::list_menu);
        let (tools, tr) = btn(ui, "tools", icons::plus_circle);
        let (srch, sr2) = if searching { btn(ui, "srchx", icons::close) } else { btn(ui, "srch", icons::search) };
        let more_c = more.clicked() | slot(ui, base + 4, mr);
        let msel_c = msel.clicked() | slot(ui, base + 3, msr);
        let view_c = viewb.clicked() | slot(ui, base + 2, vr);
        let tools_c = tools.clicked() | slot(ui, base + 1, tr);
        let srch_c = srch.clicked() | slot(ui, base, sr2);
        // back arrow left of the folder title
        let back_r = Rect::from_center_size(pos2(r.left() + 28.0, cy), vec2(48.0, 48.0));
        let back_c = icon_btn(ui, back_r, "upbtn", icons::back, fg).clicked() | slot(ui, 0, back_r);
        if back_c {
            if searching {
                self.close_search();
            } else {
                self.go_up();
            }
        }
        let (title, sub) = self.drive_path().unwrap_or_else(|| match &self.loc {
            Loc::Fs(pth) => {
                let s = pth.to_string_lossy().to_string();
                let name = if s == STORAGE {
                    "Internal Storage".to_string()
                } else if s == "/" {
                    "/".to_string()
                } else {
                    pth.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or(s.clone())
                };
                let parent = pth.parent().map(|p| p.to_string_lossy().to_string()).unwrap_or_default();
                (name, if parent.is_empty() { s } else { parent })
            }
            Loc::Arc { file, inner, .. } => {
                let fname = file.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
                let name = if inner.is_empty() { fname.clone() } else { inner.rsplit('/').next().unwrap_or(inner).to_string() };
                (name, format!("{}/{}", file.display(), inner))
            }
        });
        let left = back_r.right() + 2.0;
        let title_w = if searching { ((x - left) * 0.42).min(260.0) } else { x - left - 4.0 };
        let tb = Rect::from_min_max(pos2(left, r.top() + 4.0), pos2(left + title_w, r.bottom() - 4.0));
        let resp = ui.interact(tb, Id::new("titleblk"), Sense::click());
        if resp.is_pointer_button_down_on() {
            p.rect_filled(tb, 3.0, fg.gamma_multiply(0.1));
        }
        let tw = tb.width() - 20.0;
        let big = r.height() > 52.0;
        text(&p, pos2(tb.left() + 8.0, cy - if big { 21.0 } else { 19.0 }), &title, 17.0, fg, tw, true);
        text_tail(&p, pos2(tb.left() + 8.0, cy + if big { 2.0 } else { 1.0 }), sub.trim_end_matches('/'), 14.0, fg, tw);
        icons::dropdown(&p, pos2(tb.right() - 8.0, tb.bottom() - 7.0), 10.0, fg);
        let title_c = resp.clicked() | slot(ui, 1, tb);
        if title_c {
            self.open_nav_menu(pos2(tb.right(), tb.top()));
        }
        if let Some(se) = &mut self.search {
            let fr = Rect::from_min_max(pos2(tb.right() + 10.0, cy - 20.0), pos2(x - 6.0, cy + 20.0));
            let before = se.text.clone();
            if se.focus || ui.ctx().memory(|m|m.has_focus(ui.make_persistent_id("searchbox"))){focus_fill(ui.painter(),fr);}
            let te = ui.put(
                fr,
                egui::TextEdit::singleline(&mut se.text)
                    .id_salt("searchbox")
                    .hint_text(egui::RichText::new("Search").size(19.0).color(fg.gamma_multiply(0.55)))
                    .text_color(fg)
                    .font(FontId::proportional(19.0))
                    .margin(vec2(4.0, 8.0))
                    .frame(egui::Frame::NONE),
            );
            if te.has_focus(){ui.painter().rect_stroke(fr,0.0,Stroke::new(1.5,t.bar_fg.gamma_multiply(0.55)),egui::StrokeKind::Inside);}
            let field_activate = slot(ui, 2, fr);
            if se.focus || field_activate || te.clicked() {
                te.request_focus();
                platform::show_keyboard();
                se.focus = false;
            }
            if se.text != before {
                se.last_edit = Instant::now();
            }
        }
        if srch_c {
            if searching {
                let empty = self.search.as_ref().map(|s| s.text.is_empty()).unwrap_or(true);
                if empty {
                    self.close_search();
                } else if let Some(se) = &mut self.search {
                    se.text.clear();
                    se.last_edit = Instant::now();
                    se.focus = true;
                }
            } else {
                self.open_search();
            }
        }
        if tools_c {
            let acts = self.tools_acts();
            self.dialog = Dialog::Menu { anchor: pos2(tr.right(), tr.top()), acts, nav: vec![] };
        }
        if view_c {
            let _ = vr;
            self.dialog = Dialog::ViewBox;
            self.vb_pos = (0, 0);
        }
        if msel_c {
            self.do_act(Act::MultiSelect, vec![]);
            if fb {
                self.focus_bar = false;
                self.cursor = self.items.iter().position(|i| !i.up).unwrap_or(0);
                self.scroll_pending = true;
            }
        }
        if more_c {
            self.dialog = Dialog::Menu { anchor: pos2(mr.right(), mr.top()), acts: self.more_acts(), nav: vec![] };
        }
        let _ = sr_unused();
    }


    pub(super) fn vertical_path(&mut self, ui: &mut Ui, t: &Theme) {
        let r = ui.max_rect();
        if let Some(se) = &mut self.search {
            let before = se.text.clone();
            if se.focus || ui.ctx().egui_wants_keyboard_input(){focus_fill(ui.painter(),r.shrink2(vec2(8.0,5.0)));}
            let te = ui.put(r.shrink2(vec2(8.0, 5.0)), egui::TextEdit::singleline(&mut se.text).id_salt("searchbox").hint_text("Search").text_color(t.bar_fg).font(FontId::proportional(19.0)).frame(egui::Frame::NONE));
            if se.focus || te.clicked() { te.request_focus(); platform::show_keyboard(); se.focus = false; }
            if se.text != before { se.last_edit = Instant::now(); }
        } else {
            let path = match &self.loc { Loc::Fs(p) => p.display().to_string(), Loc::Arc {file,inner,..} => format!("{}/{}",file.display(),inner) };
            text_tail(ui.painter(), r.min + vec2(12.0,17.0), &path,17.0,t.bar_fg,r.width()-28.0);
            if ui.interact(r,Id::new("vertical_path"),Sense::click()).clicked() { self.open_nav_menu(r.left_bottom()); }
        }
    }

    pub(super) fn vertical_toolbar(&mut self,ui:&mut Ui,t:&Theme){
        let r=ui.max_rect();let searching=self.search.is_some();let mut action=None;
        let pitch=(self.s.toolbar_size as f32).min((r.height()-60.0)/6.0).clamp(32.0,56.0);
        if self.multi {
            self.bar_count=4;
            for (k,glyph) in [icons::close as Glyph,if self.in_drive(){icons::copy}else if matches!(self.loc,Loc::Arc{..}){icons::extract}else{icons::compress},icons::multi,icons::more].into_iter().enumerate(){
                let y=if k==0{r.bottom()-pitch}else{r.top()+(k-1) as f32*pitch};let rect=Rect::from_min_size(pos2(r.left(),y),vec2(r.width(),pitch));
                if self.focus_bar && nav_active() && self.bar_idx==k{focus_fill(ui.painter(),rect);if self.bar_act{action=Some((k,rect));}}
                if icon_btn(ui,rect,&format!("vtool{k}"),glyph,t.bar_fg).clicked(){action=Some((k,rect));}
            }
        }else{
            self.bar_count=7;
            for (k,glyph) in [icons::settings as Glyph,icons::double_check,icons::list_menu,icons::plus_circle,if searching{icons::close}else{icons::search}].into_iter().enumerate(){
                let rect=Rect::from_min_size(pos2(r.left(),r.top()+k as f32*pitch),vec2(r.width(),pitch));
                if self.focus_bar && nav_active() && self.bar_idx==k{focus_fill(ui.painter(),rect);if self.bar_act{action=Some((k,rect));}}
                if icon_btn(ui,rect,&format!("vtool{k}"),glyph,t.bar_fg).clicked(){action=Some((k,rect));}
            }
            let back=Rect::from_min_size(pos2(r.left(),r.bottom()-pitch),vec2(r.width(),pitch));
            let path=Rect::from_min_max(pos2(r.left(),r.top()+5.0*pitch),back.left_top()+vec2(r.width(),0.0));
            if self.focus_bar && nav_active(){let rect=if self.bar_idx==5{path}else{back};if self.bar_idx>=5{focus_fill(ui.painter(),rect);if self.bar_act{action=Some((self.bar_idx,rect));}}}
            if icon_btn(ui,back,"vtool6",icons::back,t.bar_fg).clicked(){action=Some((6,back));}
            if path.height()>20.0{
                let (name,location)=self.drive_path().unwrap_or_else(||match &self.loc{Loc::Fs(p)=>(p.file_name().map(|s|s.to_string_lossy().into_owned()).unwrap_or_else(||"Internal Storage".into()),p.display().to_string()),Loc::Arc{file,inner,..}=>(file.file_name().unwrap_or_default().to_string_lossy().into_owned(),format!("{}/{}",file.display(),inner))});
                for (offset,label,size) in [(10.0,name.as_str(),16.0),(-10.0,location.as_str(),12.0)]{
                    let galley=layout(ui.painter(),label,size,t.bar_fg,path.height()-20.0,1);
                    ui.painter().add(egui::epaint::TextShape::new(pos2(path.center().x+offset,path.top()+10.0),galley,t.bar_fg).with_angle(std::f32::consts::FRAC_PI_2));
                }
                if ui.interact(path,Id::new("vtool5"),Sense::click()).clicked(){action=Some((5,path));}
            }
        }
        self.bar_act=false;
        if let Some((k,rect))=action{
            if self.multi{
                let targets=self.toolbar_targets();
                match k{0=>{self.multi=false;self.new_archive_mode=false;self.sel.clear();self.clear_drive_selection();},1 if !targets.is_empty()=>{self.new_archive_mode=false;self.do_act(if self.in_drive(){Act::Copy}else if matches!(self.loc,Loc::Arc{..}){Act::ExtractDlg}else{Act::CompressDlg},targets);},2=>self.dialog=Dialog::Menu{anchor:rect.right_top(),acts:vec![(Act::SelectAll,true),(Act::SelectInvert,true),(Act::SelectNone,true)],nav:vec![]},3 if !targets.is_empty()=>self.sheet_for(targets),_=>self.toast("Select some files first".into())}
            }else{match k{
                0=>self.dialog=Dialog::Menu{anchor:rect.right_top(),acts:self.more_acts(),nav:vec![]},
                1=>{self.do_act(Act::MultiSelect,vec![]);self.focus_bar=false;},
                2=>{self.dialog=Dialog::ViewBox;self.vb_pos=(0,0);},
                3=>self.dialog=Dialog::Menu{anchor:rect.right_top(),acts:self.tools_acts(),nav:vec![]},
                4=>if searching{self.close_search();}else{self.open_search();},
                5=>self.open_nav_menu(rect.right_top()),
                _=>if searching{self.close_search();}else{self.go_up();},
            }}
        }
    }

    pub(super) fn view_acts(&self) -> Vec<(Act, bool)> {
        vec![
            (Act::Header(0), false),
            (Act::ViewMode(1), self.s.view == 1),
            (Act::ViewMode(0), self.s.view == 0),
            (Act::ViewMode(2), self.s.view == 2),
            (Act::ToggleHidden, self.s.hidden),
            (Act::Header(1), false),
            (Act::Sort(0), self.s.sort == 0),
            (Act::Sort(2), self.s.sort == 2),
            (Act::Sort(3), self.s.sort == 3),
            (Act::Sort(1), self.s.sort == 1),
            (Act::SortAsc, !self.s.desc),
            (Act::SortDescending, self.s.desc),
        ]
    }

    pub(super) fn open_search(&mut self) {
        let root = if self.in_drive() { PathBuf::new() } else { match &self.loc {
            Loc::Fs(p) => p.clone(),
            _ => {
                self.toast("Search works in folders, not inside archives".into());
                return;
            }
        }};
        self.multi = false;
        self.sel.clear();
        self.clear_drive_selection();
        self.search = Some(Search {
            text: String::new(),
            chips: 0,
            root,
            started: None,
            last_edit: Instant::now(),
            gen: Arc::new(std::sync::atomic::AtomicU64::new(0)),
            results: Arc::new(std::sync::Mutex::new((0, vec![], false))),
            shown: (u64::MAX, 0),
            // The field owns focus and requests the Android IME on the next frame.
            focus: true,
        });
        self.focus_side = false;
        self.focus_bar = true;
        self.bar_idx=if self.s.toolbar_edge>=2{4}else{2};
        self.focus_chips = false;
        self.chip_idx = 0;
        platform::show_keyboard();
        self.ctx.request_repaint();
        self.items.clear();
        self.cursor = 0;
    }

    pub(super) fn close_search(&mut self) {
        if let Some(se) = self.search.take() {
            se.gen.fetch_add(1, Ordering::Relaxed);
        }
        self.focus_chips = false;self.focus_bar=false;
        self.refresh();
    }

    /// Start/refresh the background search and copy new results into the list.
    pub(super) fn pump_search(&mut self) {
        let hidden = self.s.hidden;
        let ctx = self.ctx.clone();
        let Some(se) = &mut self.search else { return };
        let key = (se.text.trim().to_string(), se.chips);
        if se.started.as_ref() != Some(&key) && se.last_edit.elapsed() > Duration::from_millis(250) {
            let my = se.gen.fetch_add(1, Ordering::Relaxed) + 1;
            if let Ok(mut r) = se.results.lock() {
                *r = (my, vec![], false);
            }
            se.started = Some(key.clone());
            if key.0.is_empty() && key.1 == 0 {
                if let Ok(mut r) = se.results.lock() {
                    r.2 = true;
                }
            } else {
                let (root, gen, out) = (se.root.clone(), se.gen.clone(), se.results.clone());
                std::thread::spawn(move || run_search(root, key.0, key.1, hidden, my, gen, out, ctx));
            }
        } else if se.started.as_ref() != Some(&key) {
            self.ctx.request_repaint_after(Duration::from_millis(260));
        }
        let Some(se) = &mut self.search else { return };
        let snapshot = se.results.lock().ok().map(|r| (r.0, r.1.len(), r.2));
        if let Some((g, n, _)) = snapshot {
            if se.shown != (g, n) {
                se.shown = (g, n);
                let items = se.results.lock().map(|r| r.1.clone()).unwrap_or_default();
                self.items = items;
                if self.cursor >= self.items.len() {
                    self.cursor = 0;
                }
            }
        }
    }

    pub(super) fn chips_bar(&mut self, ui: &mut Ui, t: &Theme) {
        let focus_chip = (self.focus_chips && nav_active()).then_some(self.chip_idx);
        let Some(se) = &mut self.search else { return };
        egui::ScrollArea::horizontal().id_salt("chips").show(ui, |ui| {
            ui.horizontal_centered(|ui| {
                ui.add_space(8.0);
                for (k, label) in CHIP_LABELS.iter().enumerate() {
                    let col = hex(CHIP_COLORS[k]);
                    let on = se.chips & (1 << k) != 0;
                    let fid = FontId::proportional(16.0);
                    let tw = if label.is_empty() { 0.0 } else { ui.painter().layout_no_wrap(label.to_string(), fid.clone(), col).size().x };
                    let w = 16.0 + 26.0 + if label.is_empty() { 4.0 } else { 6.0 + tw } + 14.0;
                    let (r, resp) = ui.allocate_exact_size(vec2(w, 40.0), Sense::click());
                    let pnt = ui.painter();
                    if on {
                        pnt.rect_filled(r, 20.0, col.gamma_multiply(0.35));
                    } else if resp.is_pointer_button_down_on() {
                        pnt.rect_filled(r, 20.0, col.gamma_multiply(0.15));
                    }
                    pnt.rect_stroke(r.shrink(1.0), 20.0, Stroke::new(2.0, col), egui::StrokeKind::Inside);
                    icons::chip_glyph(pnt, pos2(r.left() + 16.0 + 13.0, r.center().y), 26.0, k, col);
                    if !label.is_empty() {
                        pnt.text(pos2(r.left() + 16.0 + 26.0 + 6.0, r.center().y), Align2::LEFT_CENTER, *label, fid, t.bar_fg);
                    }
                    if focus_chip == Some(k) {
                        focus_fill(pnt, r);
                        ui.scroll_to_rect(r, None);
                    }
                    if resp.clicked() {
                        se.chips ^= 1 << k;
                        se.last_edit = Instant::now() - Duration::from_secs(1);
                    }
                    ui.add_space(6.0);
                }
            });
        });
    }

    pub(super) fn open_nav_menu(&mut self, anchor: Pos2) {
        if !self.drive_sizes_pending && self.drive_sizes_at.map(|at|at.elapsed()>Duration::from_secs(30)).unwrap_or(true){
            self.drive_sizes_pending=true;let drives: Vec<_> = self.storages().into_iter().filter(|(_, path, _)| !path.starts_with("saf:")).collect();let tx=self.tx.clone();let ctx=self.ctx.clone();
            std::thread::spawn(move||{let sizes=drives.into_iter().filter_map(|(_,path,_)|platform::storage_space(&path).map(|s|(path,s))).collect();let _=tx.send(Msg::DriveSizes(sizes));ctx.request_repaint();});
        }
        let nav: Vec<(String, String, icons::FolderKind)> = self.places();
        let mut acts = vec![];
        if let Loc::Fs(p) = &self.loc {
            let ps = p.to_string_lossy().to_string();
            acts.push(if self.s.favorites.contains(&ps) { (Act::RemoveFav, true) } else { (Act::AddFav, true) });
        }
        self.dialog = Dialog::Menu { anchor, acts, nav };
    }

    // ------------------------------------------------------------ dialogs
    pub(super) fn dialogs(&mut self, ctx: &egui::Context, t: &Theme) {
        let location_theme=*t;
        let mut menu_t = *t;
        menu_t.dialog = t.bar; menu_t.bg = t.bar; menu_t.text = t.bar_fg;
        menu_t.sub = t.bar_fg.gamma_multiply(0.78); menu_t.accent = t.bar_fg;
        menu_t.divider = t.bar_fg.gamma_multiply(0.20);
        let t = if matches!(self.dialog, Dialog::Menu { .. } | Dialog::Sheet { .. } | Dialog::ViewBox) { &menu_t } else { t };
        let screen = ctx.content_rect();
        let dw = (screen.width() - 56.0).min(400.0);
        match self.dialog.clone() {
            Dialog::None => {self.pop_anim.0.clear();for id in ["menu","sheet","viewbox"]{ctx.set_transform_layer(egui::LayerId::new(egui::Order::Foreground,Id::new(id)),egui::emath::TSTransform::IDENTITY);}},
            Dialog::Menu { anchor, acts, nav } => {
                let is_location=!nav.is_empty();
                let reverse_locations=is_location && self.s.toolbar_edge==1;
                let t=if is_location {&location_theme}else{t};
                let mut location_bounds=screen;
                if self.bar_rect.is_positive(){match self.s.toolbar_edge {0=>location_bounds.min.y=self.bar_rect.bottom(),1=>location_bounds.max.y=self.bar_rect.top(),2=>location_bounds.min.x=self.bar_rect.right(),_=>location_bounds.max.x=self.bar_rect.left()}}
                let places=self.places_rect();
                if is_location && places.is_positive() && self.s.storage_edge>=2 && self.s.toolbar_edge!=1 {location_bounds.min.y=places.top();}
                let w = if nav.is_empty() {230.0}else{location_bounds.width().max(1.0)};
                let h = acts.len() as f32*48.0+nav.len() as f32*50.0 + if is_location{0.0}else{16.0} + if !nav.is_empty() && !acts.is_empty() { 1.0 } else { 0.0 } - acts.iter().filter(|a| matches!(a.0, Act::Header(_))).count() as f32 * 9.0;
                let mut pos = pos2(anchor.x - w, anchor.y);
                if nav.is_empty() && anchor.x < screen.center().x {
                    pos.x = anchor.x;
                }
                if !is_location {pos.x = pos.x.clamp(screen.left() + 6.0, (screen.right() - w - 6.0).max(screen.left()+6.0));}
                pos.y = pos.y.min(screen.bottom() - h - 6.0).max(screen.top() + 6.0);
                // menus from the bottom bar pop up from behind it
                let from_bar = self.bar_rect.is_positive();
                let pop = if is_location {let height=h.min(location_bounds.height()).max(1.0);Some(Pop{pos:pos2(location_bounds.left(),if self.s.toolbar_edge==1{location_bounds.bottom()-height}else{location_bounds.top()}),h:height,clip:location_bounds,anim:1.0,key:0})}else if from_bar { Some(self.pop_geom(ctx, &format!("menu{}{}", anchor.x as i32, acts.len() + nav.len()), "menu", pos.x, w, h, false)) } else { None };
                if let Some(pp) = &pop {
                    pos = pp.pos;
                }
                let view_h = pop.map(|pp| pp.h).unwrap_or(screen.height() - 24.0);
                #[cfg(test)] let mut menu_rows=Vec::new();
                let mut chosen: Option<Act> = None;
                let mut chosen_nav: Option<String> = None;
                let checkable = |a: Act| matches!(a, Act::ViewMode(_) | Act::Sort(_) | Act::SortDesc | Act::ToggleHidden | Act::SortAsc | Act::SortDescending);
                let frame = if pop.is_some() { egui::Frame::NONE } else { egui::Frame::new().fill(t.dialog).corner_radius(4).shadow(egui::epaint::Shadow { offset: [0, 4], blur: 16, spread: 0, color: Color32::from_black_alpha(100) }) };
                let menu_id=Id::new(("toolbar-menu",acts.len(),nav.len()));
                let m = egui::Modal::new(menu_id)
                    .backdrop_color(Color32::from_black_alpha(if is_location{0}else{20}))
                    .area(egui::Modal::default_area(menu_id).anchor(Align2::LEFT_TOP, pos - screen.min).constrain(pop.is_none()))
                    .frame(frame)
                    .show(ctx, |ui| {
                        if let Some(pp) = &pop {
                            if is_location {
                                ui.set_clip_rect(pp.clip);ui.set_width(w);ui.set_height(pp.h);
                                let r=Rect::from_min_size(pp.pos,vec2(w,pp.h));
                                let fill=Color32::from_rgba_unmultiplied(t.side.r(),t.side.g(),t.side.b(),220);
                                ui.painter().rect_filled(r,0.0,fill);
                                if places.is_positive(){ui.painter().rect_filled(r.intersect(places),0.0,t.side);}
                            }else{pop_begin(ui, pp, w, t.dialog, false);}
                        }
                        ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
                        let sa_key = pop.map(|pp| pp.key).unwrap_or(0);
                        egui::ScrollArea::vertical().id_salt(("menu", sa_key)).auto_shrink([false,false]).max_height(view_h).show(ui, |ui| {
                            ui.add_space(if is_location{0.0}else{8.0});
                            if reverse_locations{
                                for (a,enabled) in &acts{
                                    let (r,response)=ui.allocate_exact_size(vec2(w,48.0),Sense::click());
                                    press(ui,&response,r,t);if let Some(glyph)=act_icon(*a){glyph(ui.painter(),pos2(r.left()+26.0,r.center().y),22.0,t.sub);}
                                    text(ui.painter(),pos2(r.left()+54.0,r.center().y-9.0),&act_label(*a,&self.s),15.5,t.text,w-62.0,false);
                                    #[cfg(test)] menu_rows.push((r,ui.clip_rect()));
                                    if *enabled && (response.clicked()||nav_item(ui,r).activate){chosen=Some(*a);}
                                }
                                if !acts.is_empty(){let (r,_)=ui.allocate_exact_size(vec2(w,1.0),Sense::hover());ui.painter().line_segment([r.left_center(),r.right_center()],Stroke::new(1.0,t.divider));}
                            }
                            let location_indices:Vec<usize>=if reverse_locations{(0..nav.len()).rev().collect()}else{(0..nav.len()).collect()};
                            for index in location_indices {let (label,path,g)=&nav[index];
                                let (r, resp) = ui.allocate_exact_size(vec2(w, 50.0), Sense::click());
                                press(ui, &resp, r, t);
                                #[cfg(test)] menu_rows.push((r,ui.clip_rect()));
                                let current = matches!(&self.loc, Loc::Fs(p) if p.to_string_lossy() == *path);
                                icons::place_icon(ui.painter(), Rect::from_center_size(pos2(r.left() + 18.0, r.center().y), vec2(26.0, 26.0)), *g, t.folder);
                                let _ = current;
                                let size=if path == "saf:drive:root" { self.drive_cache.quota } else { self.drive_sizes.get(path).copied() };let size_w=if size.is_some(){140.0}else{0.0};
                                text(ui.painter(),pos2(r.left()+37.0,r.top()+5.0),label,15.0,t.bar_fg,(w-49.0-size_w).max(40.0),false);
                                let subtitle = if path == "saf:drive:root" { i18n::tr("My Drive") } else if path.starts_with("saf:") { i18n::tr("Android folder") } else { std::borrow::Cow::Borrowed(path.as_str()) };
                                text_tail(ui.painter(),pos2(r.left()+37.0,r.top()+27.0),subtitle.as_ref(),13.0,t.sub2,(w-49.0-size_w).max(40.0));
                                if let Some((available,total))=size {
                                    ui.painter().text(pos2(r.right()-12.0,r.top()+10.0),Align2::RIGHT_TOP,format!("{} Free",drive_capacity(available)),FontId::proportional(13.0),t.text);
                                    ui.painter().text(pos2(r.right()-12.0,r.top()+32.0),Align2::RIGHT_TOP,format!("{} Total",drive_capacity(total)),FontId::proportional(13.0),t.sub);
                                }
                                if resp.clicked() || nav_item(ui, r).activate {
                                    chosen_nav = Some(path.clone());
                                }
                            }
                            if !reverse_locations && !nav.is_empty() && !acts.is_empty() {
                                let (r, _) = ui.allocate_exact_size(vec2(w, 1.0), Sense::hover());
                                ui.painter().line_segment([r.left_center(), r.right_center()], Stroke::new(1.0, t.divider));
                            }
                            for (k, (a, flag)) in acts.iter().enumerate().filter(|_|!reverse_locations) {
                                if let Act::Header(_) = a {
                                    if k > 0 {
                                        let (r, _) = ui.allocate_exact_size(vec2(w, 9.0), Sense::hover());
                                        ui.painter().line_segment([r.left_center(), r.right_center()], Stroke::new(1.0, t.divider));
                                    }
                                    let (r, _) = ui.allocate_exact_size(vec2(w, 30.0), Sense::hover());
                                    text(ui.painter(), pos2(r.left() + 16.0, r.center().y - 8.0), &act_label(*a, &self.s), 13.0, t.accent, w - 24.0, true);
                                    continue;
                                }
                                if matches!(a, Act::SortAsc) && k > 0 {
                                    let (r, _) = ui.allocate_exact_size(vec2(w, 9.0), Sense::hover());
                                    ui.painter().line_segment([pos2(r.left() + 16.0, r.center().y), pos2(r.right() - 16.0, r.center().y)], Stroke::new(1.0, t.divider));
                                }
                                let enabled = checkable(*a) || *flag;
                                let (r, resp) = ui.allocate_exact_size(vec2(w, 48.0), if enabled { Sense::click() } else { Sense::hover() });
                                press(ui, &resp, r, t);
                                #[cfg(test)] menu_rows.push((r,ui.clip_rect()));
                                let col = if enabled { t.text } else { t.sub.gamma_multiply(0.6) };
                                let mut lx = r.left() + 16.0;
                                if checkable(*a) {
                                    if matches!(a, Act::ViewMode(_) | Act::Sort(_) | Act::SortAsc | Act::SortDescending) {
                                        radio(ui.painter(), pos2(r.left() + 26.0, r.center().y), *flag, t);
                                    } else {
                                        checkbox(ui.painter(), pos2(r.left() + 26.0, r.center().y), *flag, t);
                                    }
                                    lx = r.left() + 54.0;
                                } else if let Some(g) = act_icon(*a) {
                                    g(ui.painter(), pos2(r.left() + 26.0, r.center().y), 22.0, if enabled { t.sub } else { t.sub.gamma_multiply(0.5) });
                                    lx = r.left() + 54.0;
                                }
                                text(ui.painter(), pos2(lx, r.center().y - 9.0), &act_label(*a, &self.s), 15.5, col, w - (lx - r.left()) - 8.0, false);
                                let hit = if enabled { nav_item(ui, r) } else { Hit::default() };
                                if enabled && (resp.clicked() || hit.activate) {
                                    chosen = Some(*a);
                                }
                            }
                            ui.add_space(if is_location{0.0}else{8.0});
                        });
                    });
                #[cfg(test)] ctx.data_mut(|d|d.insert_temp(Id::new("test-menu-rows"),menu_rows));
                if let Some(p) = chosen_nav {
                    self.dialog = Dialog::None;
                    self.arc = None;
                    self.multi = false;
                    self.navigate(Loc::Fs(PathBuf::from(p)));
                } else if let Some(a) = chosen {
                    let targets: Vec<String> = self.sel.iter().cloned().collect();
                    self.dialog = Dialog::None;
                    self.do_act(a, targets);
                } else if m.should_close() {
                    self.dialog = Dialog::None;
                }
            }
            Dialog::Sheet { title, targets, acts } => {
                // bottom sheet
                // ZArchiver-style sheet: about half the width in landscape, full width in portrait,
                // sitting on the bottom bar and showing every action that fits
                let sw = if screen.width() > screen.height() { (screen.width() * 0.534).max(360.0).min(screen.width()) } else { screen.width() };
                let want = 49.0 + acts.len() as f32 * 48.0 + 8.0;
                let pop = self.pop_geom(ctx, &format!("sheet:{title}:{}", acts.len()), "sheet", screen.center().x - sw / 2.0, sw, want, true);
                let h = pop.h;
                let mut chosen = None;
                let m = egui::Modal::new(Id::new("sheet"))
                    .backdrop_color(Color32::TRANSPARENT)
                    .area(egui::Modal::default_area(Id::new("sheet")).anchor(Align2::LEFT_TOP, pop.pos - screen.min).constrain(false))
                    .frame(egui::Frame::NONE)
                    .show(ctx, |ui| {
                        pop_begin(ui, &pop, sw, t.dialog, true);
                        let (hr, _) = ui.allocate_exact_size(vec2(sw, 48.0), Sense::hover());
                        let it = self.items.iter().find(|i| targets.len() == 1 && i.name == targets[0]).cloned();
                        if let Some(it) = &it {
                            icons::file_icon(ui.painter(), Rect::from_center_size(pos2(hr.left() + 28.0, hr.center().y), vec2(28.0, 28.0)), it.icon, &it.name, t.folder, t.dark);
                        }
                        text(ui.painter(), pos2(hr.left() + if it.is_some() { 54.0 } else { 16.0 }, hr.center().y - 10.0), &title, 16.5, t.text, sw - 70.0, true);
                        ui.painter().line_segment([hr.left_bottom(), hr.right_bottom()], Stroke::new(1.0, t.divider));
                        egui::ScrollArea::vertical().id_salt(("sheet", pop.key)).max_height(h - 49.0).min_scrolled_height(h - 49.0).show(ui, |ui| {
                            for a in &acts {
                                let (r, resp) = ui.allocate_exact_size(vec2(sw, 48.0), Sense::click());
                                press(ui, &resp, r, t);
                                if let Some(g) = act_icon(*a) {
                                    g(ui.painter(), pos2(r.left() + 28.0, r.center().y), 22.0, t.sub);
                                }
                                let mut l = act_label(*a, &self.s);
                                if matches!(a, Act::CompressZip | Act::Compress7z) && targets.len() == 1 {
                                    let n = targets[0].rsplit('/').next().unwrap_or(&targets[0]);
                                    let stem = if self.items.iter().any(|i| i.name == targets[0] && i.is_dir) { n.to_string() } else { archive_stem(Path::new(n)) };
                                    l = format!("Compress to {stem}.{}", if *a == Act::CompressZip { "zip" } else { "7z" });
                                }
                                if *a == Act::ExtractNamed {
                                    if let Some(n) = targets.first() {
                                        if targets.len() == 1 {
                                            l = format!("Extract to ./{}/", archive_stem(Path::new(n.rsplit('/').next().unwrap_or(n))));
                                        }
                                    }
                                }
                                text(ui.painter(), pos2(r.left() + 64.0, r.center().y - 9.5), &l, 16.0, t.text, sw - 80.0, false);
                                if resp.clicked() || nav_item(ui, r).activate {
                                    chosen = Some(*a);
                                }
                            }
                            ui.add_space(8.0);
                        });
                    });
                if let Some(a) = chosen {
                    self.do_act(a, targets);
                } else if m.should_close() {
                    self.dialog = Dialog::None;
                }
            }
            Dialog::Compress(mut d) => {
                let mut act = 0;
                let (_, close) = modal(ctx, "compress", t, dw, |ui| {
                    dlg_title(ui, "Compress", t);
                    egui::ScrollArea::vertical().max_height(screen.height() * 0.62).show(ui, |ui| {
                        ui.spacing_mut().item_spacing = vec2(0.0, 6.0);
                        label(ui, "Archive name:", t);
                        if field_btn(ui, "cname", &mut d.name, t, false, "archive", icons::new_folder, false).1 {
                            act = 3;
                        }
                        text_tail(ui.painter(), ui.cursor().min, &format!("in {}", d.dir), 12.5, t.sub, ui.available_width());
                        ui.add_space(18.0);
                        let names: Vec<&str> = Format::ALL.iter().map(|f| f.label()).collect();
                        ui.columns(2, |c| {
                            label(&mut c[0], "Archive format:", t);
                            if combo(&mut c[0], "fmt", &mut d.fmt, &names, t) {
                                d.level = if Format::ALL[d.fmt] == Format::Zip { self.s.level_zip } else { self.s.level_7z };
                            }
                            label(&mut c[1], "Compression level:", t);
                            if Format::ALL[d.fmt].has_levels() {
                                combo(&mut c[1], "lvl", &mut d.level, &archive::LEVELS, t);
                            } else {
                                c[1].label(egui::RichText::new("—").size(15.0).color(t.sub));
                            }
                        });
                        let f = Format::ALL[d.fmt];
                        if f.supports_password() {
                            ui.add_space(4.0);
                            if f == Format::Zip { check_row(ui, &mut d.zip_legacy, "ZipCrypto (legacy compatibility)", t); }
                            if f == Format::SevenZ { check_row(ui, &mut d.encrypt_names, "Encrypt file names", t); }
                            label(ui, "Password:", t);
                            let sp = d.show_pwd;
                            if field_btn(ui, "cpwd", &mut d.pwd, t, !sp, "no password", icons::key, sp).1 {
                                d.show_pwd = !d.show_pwd;
                            }
                        } else if f.is_autocomp() && (d.sources.len() != 1 || d.sources.iter().any(|s| s.is_dir())) {
                            ui.label(egui::RichText::new(format!("{} accepts one input at a time. Select separate output to process multiple files.", f.label())).size(13.0).color(Color32::from_rgb(0xE5, 0x73, 0x73)));
                        } else if f.single_file() && (d.sources.len() > 1 || d.sources.iter().any(|s| s.is_dir())) {
                            ui.label(egui::RichText::new(format!("{} holds one file only — choose tar.{} for folders.", f.label(), f.ext())).size(13.0).color(Color32::from_rgb(0xE5, 0x73, 0x73)));
                        }
                        if f == Format::ChdCd && d.sources.len() == 1 && !d.sources[0].is_dir() {
                            ui.label(egui::RichText::new("Choose one CUE file; its referenced BIN tracks must stay beside it.").size(13.0).color(t.sub));
                        } else if f.is_autocomp() {
                            ui.label(egui::RichText::new(match f {
                                Format::Cso => "Creates a lossless CSO from one PSP ISO. ArchComp does not browse CSO files yet.",
                                Format::ChdDvd => "Creates a lossless DVD CHD from one ISO. ArchComp does not browse CHD files yet.",
                                Format::Rvz => "Creates a lossless GameCube/Wii RVZ from one ISO. ArchComp does not browse RVZ files yet.",
                                _ => "AutoComp compares ZIP encodings and keeps a valid archive with the smaller result.",
                            }).size(13.0).color(t.sub));
                        }
                        ui.add_space(4.0);
                        if f == Format::SevenZ {
                            check_row(ui, &mut d.solid, "Solid archive (smaller, slower to extract single files)", t);
                        }
                        check_row(ui, &mut d.del, "Delete source files after compression", t);
                        if d.sources.len() > 1 {
                            check_row(ui, &mut d.separate, "Create a separate archive for each item", t);
                        }
                        if !f.is_autocomp() {
                            label(ui, "Split into volumes (.001, .002, …):", t);
                            let names: Vec<&str> = SPLIT_SIZES.iter().map(|x| x.0).collect();
                            combo(ui, "split", &mut d.split, &names, t);
                        }
                    });
                    ui.add_space(4.0);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if flat_button(ui, "OK", t.accent) {
                            act = 2;
                        }
                        if flat_button(ui, "CANCEL", t.accent) {
                            act = 1;
                        }
                    });
                });
                match act {
                    1 => self.dialog = Dialog::None,
                    2 => {
                        if d.name.trim().is_empty() && !d.separate {
                            self.toast("Enter an archive name".into());
                            self.dialog = Dialog::Compress(d);
                        } else {
                            self.dialog = Dialog::None;
                            self.start_compress(*d);
                        }
                    }
                    3 => {
                        let cur = PathBuf::from(&d.dir);
                        self.dialog = Dialog::Pick(Box::new(FolderPick { cur, then: PickFor::Compress(d) }));
                    }
                    _ => self.dialog = if close { Dialog::None } else { Dialog::Compress(d) },
                }
            }
            Dialog::Extract(mut d) => {
                let mut act = 0;
                let (_, close) = modal(ctx, "extract", t, dw, |ui| {
                    dlg_title(ui, "Extract", t);
                    text(ui.painter(), ui.cursor().min, &d.file.file_name().unwrap_or_default().to_string_lossy(), 14.0, t.sub, dw, false);
                    ui.add_space(22.0);
                    if let Some(o) = &d.only {
                        label(ui, &format!("{} selected item(s)", o.len()), t);
                    }
                    label(ui, "Extract to:", t);
                    if field_btn(ui, "xdest", &mut d.dest, t, false, "/storage/emulated/0/…", icons::new_folder, false).1 {
                        act = 3;
                    }
                    ui.add_space(6.0);
                    label(ui, "Password (if the archive is encrypted):", t);
                    let sp = d.show_pwd;
                    if field_btn(ui, "xpwd", &mut d.pwd, t, !sp, "", icons::key, sp).1 {
                        d.show_pwd = !d.show_pwd;
                    }
                    ui.add_space(6.0);
                    label(ui, "If a file already exists:", t);
                    let mut ow = d.overwrite as usize;
                    combo(ui, "ow", &mut ow, &OVERWRITE_LABELS, t);
                    d.overwrite = ow as u8;
                    ui.add_space(4.0);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if flat_button(ui, "OK", t.accent) {
                            act = 2;
                        }
                        if flat_button(ui, "CANCEL", t.accent) {
                            act = 1;
                        }
                    });
                });
                match act {
                    1 => self.dialog = Dialog::None,
                    2 => {
                        self.dialog = Dialog::None;
                        let mut d = *d;
                        d.asked = true;
                        self.start_extract(d);
                    }
                    3 => {
                        let mut cur = PathBuf::from(&d.dest);
                        while !cur.is_dir() {
                            match cur.parent() {
                                Some(p) => cur = p.to_path_buf(),
                                None => {
                                    cur = PathBuf::from(STORAGE);
                                    break;
                                }
                            }
                        }
                        self.dialog = Dialog::Pick(Box::new(FolderPick { cur, then: PickFor::Extract(d) }));
                    }
                    _ => self.dialog = if close { Dialog::None } else { Dialog::Extract(d) },
                }
            }
            Dialog::Pick(mut fp) => {
                let mut act = 0;
                let mut go: Option<PathBuf> = None;
                let (_, close) = modal(ctx, "pick", t, dw, |ui| {
                    dlg_title(ui, match fp.then { PickFor::FileIcon(_) => "Choose PNG icon", PickFor::Background => "Choose background", PickFor::RestoreSettings=>"Restore settings", PickFor::ShizukuDex => "Import Shizuku shell", _ => "Choose folder" }, t);
                    text_tail(ui.painter(), ui.cursor().min, &fp.cur.to_string_lossy(), 13.5, t.sub, dw);
                    ui.add_space(22.0);
                    let mut dirs: Vec<String> = std::fs::read_dir(&fp.cur)
                        .map(|rd| rd.flatten().filter(|e| e.path().is_dir() || (match fp.then { PickFor::FileIcon(_) => e.path().extension().map(|x| x.eq_ignore_ascii_case("png")).unwrap_or(false), PickFor::Background => viewers::is_image(&e.file_name().to_string_lossy()), PickFor::ShizukuDex => e.file_name() == "rish_shizuku.dex", PickFor::RestoreSettings=>e.path().extension().map(|x|x=="archbox-settings").unwrap_or(false), _ => false })).map(|e| e.file_name().to_string_lossy().to_string()).filter(|n| self.s.hidden || !n.starts_with('.')).collect())
                        .unwrap_or_default();
                    dirs.sort_by(|a, b| natural(a, b));
                    egui::ScrollArea::vertical().max_height(screen.height() * 0.5).show(ui, |ui| {
                        ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
                        let w = ui.available_width();
                        let row = |ui: &mut Ui, name: &str, up: bool| -> bool {
                            let (r, resp) = ui.allocate_exact_size(vec2(w, 44.0), Sense::click());
                            press(ui, &resp, r, t);
                            icons::file_icon(ui.painter(), Rect::from_center_size(pos2(r.left() + 16.0, r.center().y), vec2(28.0, 28.0)), if up { FileIcon::Up } else { FileIcon::Folder }, name, t.folder, t.dark);
                            text(ui.painter(), pos2(r.left() + 42.0, r.center().y - 9.0), name, 15.5, t.text, w - 46.0, false);
                            resp.clicked() || nav_item(ui, r).activate
                        };
                        if fp.cur.parent().is_some() && row(ui, "..", true) {
                            go = fp.cur.parent().map(|p| p.to_path_buf());
                        }
                        for d in &dirs {
                            if row(ui, d, false) {
                                go = Some(fp.cur.join(d));
                            }
                        }
                    });
                    ui.add_space(4.0);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if flat_button(ui, "SELECT", t.accent) {
                            act = 2;
                        }
                        if flat_button(ui, "CANCEL", t.accent) {
                            act = 1;
                        }
                        if flat_button(ui, "NEW FOLDER", t.accent) {
                            act = 3;
                        }
                    });
                });
                if let Some(g) = go {
                    if g.is_file() {
                        if matches!(fp.then,PickFor::RestoreSettings){match restore_settings(&g,&self.s){Ok(settings)=>{self.s=settings;self.s.save();self.style_key=None;self.insets_at=None;self.load_file_icons();self.background_tex=None;self.refresh();self.toast("Settings restored".into());},Err(e)=>self.toast(e)}self.dialog=Dialog::None;return;}
                        if matches!(fp.then, PickFor::Background | PickFor::ShizukuDex) {
                            let is_bg = matches!(fp.then, PickFor::Background);
                            let dest = data_dir().join(if is_bg { "background.image" } else { "rish_shizuku.dex" });
                            if !is_bg || image::open(&g).is_ok() {
                                if !is_bg && dest.exists() { let _ = std::fs::remove_file(&dest); }
                                if let Err(e) = std::fs::copy(&g, &dest) { self.toast(e.to_string()); }
                                else {
                                    if is_bg { self.s.background_path = dest.to_string_lossy().into(); self.s.background = 1; self.background_tex = None; }
                                    else { rootfs::protect_dex(&dest); self.s.shizuku_dex = dest.to_string_lossy().into(); }
                                    self.s.save(); self.dialog = Dialog::None;
                                }
                            }
                            return;
                        }
                        if let PickFor::FileIcon(k) = fp.then {
                            if image::open(&g).is_ok() {
                                let dest = data_dir().join(format!("custom-icon-{k}.png"));
                                if let Err(e) = std::fs::copy(&g, &dest) { self.toast(e.to_string()); return; }
                                if k<6 {self.s.file_icons[if k==5{3}else{k}]=dest.to_string_lossy().into();}else{self.s.art_icons[k-6]=dest.to_string_lossy().into();}
                                self.s.save(); self.load_file_icons(); self.dialog = Dialog::None;
                                return;
                            } else { self.toast("Cannot read that PNG".into()); }
                        }
                    } else { fp.cur = g; }
                }
                if act==2 && matches!(fp.then,PickFor::BackupDirectory){self.s.backup_dir=fp.cur.to_string_lossy().into_owned();self.s.save();}
                if act == 2 && matches!(fp.then, PickFor::ArchiveDirectory) { self.s.arc_dir = fp.cur.to_string_lossy().into_owned(); self.s.save(); }
                let back_to = |fp: &FolderPick, set: bool| -> Dialog {
                    match fp.then.clone() {
                        PickFor::RestoreSettings | PickFor::BackupDirectory | PickFor::ArchiveDirectory | PickFor::FileIcon(_) | PickFor::Background | PickFor::ShizukuDex => Dialog::None,
                        PickFor::Extract(mut d) => {
                            if set {
                                d.dest = fp.cur.to_string_lossy().to_string();
                            }
                            Dialog::Extract(d)
                        }
                        PickFor::Compress(mut d) => {
                            if set {
                                d.dir = fp.cur.to_string_lossy().to_string();
                            }
                            Dialog::Compress(d)
                        }
                    }
                };
                match act {
                    1 => self.dialog = back_to(&fp, false),
                    2 => self.dialog = back_to(&fp, true),
                    3 => {
                        let n = archive::unique_path(&fp.cur.join("New folder"));
                        match std::fs::create_dir(&n) {
                            Ok(()) => fp.cur = n,
                            Err(e) => self.toast(format!("Cannot create folder: {e}")),
                        }
                        self.dialog = Dialog::Pick(fp);
                    }
                    _ => self.dialog = if close { back_to(&fp, false) } else { Dialog::Pick(fp) },
                }
            }
            Dialog::Password { mut text, then, wrong } => {
                let mut act = 0;
                let (_, close) = modal(ctx, "pwd", t, dw, |ui| {
                    dlg_title(ui, "Password required", t);
                    ui.label(egui::RichText::new(if wrong { "The password is incorrect. Try again:" } else { "This archive is encrypted. Enter its password:" }).size(15.0).color(if wrong { Color32::from_rgb(0xE5, 0x73, 0x73) } else { t.text }));
                    ui.add_space(4.0);
                    let r = edit(ui, &mut text, t, true, "Password");
                    if !r.has_focus() && text.is_empty() {
                        r.request_focus();
                    }
                    if r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                        act = 2;
                    }
                    ui.add_space(6.0);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if flat_button(ui, "OK", t.accent) {
                            act = 2;
                        }
                        if flat_button(ui, "CANCEL", t.accent) {
                            act = 1;
                        }
                    });
                });
                match act {
                    2 => {
                        self.dialog = Dialog::None;
                        match then {
                            PwdThen::List { file, kind } => self.open_archive(file, kind, text, String::new()),
                        }
                    }
                    1 => self.dialog = Dialog::None,
                    _ => self.dialog = if close { Dialog::None } else { Dialog::Password { text, then, wrong } },
                }
            }
            Dialog::Input { title, mut text, purpose, target } => {
                let mut act = 0;
                let (_, close) = modal(ctx, "input", t, dw, |ui| {
                    dlg_title(ui, &title, t);
                    let hint = match purpose {
                        InputFor::AppFilter => "App name or package",
                        InputFor::NewFolder => "Folder name",
                        InputFor::NewFile => "File name",
                        InputFor::Rename => "New name",
                        InputFor::Home | InputFor::ArcDir => "/storage/emulated/0/…",
                    };
                    let r = edit(ui, &mut text, t, false, hint);
                    if !r.has_focus() && ui.input(|i| i.time) - self.menu_open_time < 0.3 {
                        r.request_focus();
                    }
                    ui.add_space(6.0);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if flat_button(ui, "OK", t.accent) {
                            act = 2;
                        }
                        if flat_button(ui, "CANCEL", t.accent) {
                            act = 1;
                        }
                    });
                });
                if act == 2 {
                    self.dialog = Dialog::None;
                    let name = text.trim().to_string();
                    if matches!(purpose,InputFor::AppFilter){self.backups.query=name;return;}
                    let bad = name.is_empty() || name.contains('/') && !matches!(purpose, InputFor::Home | InputFor::ArcDir);
                    if bad {
                        self.toast("Invalid name".into());
                        return;
                    }
                    if self.in_drive() && self.drive_submit_name(&purpose, &target, &name) { return; }
                    if let (InputFor::Rename, Loc::Arc { .. }) = (purpose, &self.loc) {
                        if name != target {
                            let from = self.inner_paths(&[target.clone()]).remove(0);
                            self.run_edit(edit::Edit::Rename { from, to: name });
                        }
                        return;
                    }
                    let dir = self.fs_dir();
                    let res: Result<(), String> = match (purpose, dir) {
                        (InputFor::NewFolder, Some(d)) => {
                            let p = d.join(&name);
                            match std::fs::create_dir(&p) {
                                Ok(()) => Ok(undo::record("New folder", undo::slot(&p).map(|s| vec![(s, p.clone())]).unwrap_or_default())),
                                Err(_) if rootfs::on() => rootfs::mkdir(&p),
                                Err(e) => Err(e.to_string()),
                            }
                        }
                        (InputFor::NewFile, Some(d)) => {
                            let p = d.join(&name);
                            if p.exists() {
                                Err("A file with this name already exists".into())
                            } else {
                                match std::fs::File::create(&p) {
                                    Ok(_) => Ok(undo::record("New file", undo::slot(&p).map(|s| vec![(s, p.clone())]).unwrap_or_default())),
                                    Err(_) if rootfs::on() => rootfs::touch(&p),
                                    Err(e) => Err(e.to_string()),
                                }
                            }
                        }
                        (InputFor::Rename, Some(d)) => {
                            let to = d.join(&name);
                            if to.exists() && name != target {
                                Err("A file with this name already exists".into())
                            } else {
                                let from = d.join(&target);
                                match std::fs::rename(&from, &to) {
                                    Ok(()) => Ok(undo::record("Rename", vec![(from, to)])),
                                    Err(_) if rootfs::on() => rootfs::rename(&from, &to),
                                    Err(e) => Err(e.to_string()),
                                }
                            }
                        }
                        (InputFor::Home, _) => {
                            self.s.home = name.clone();
                            self.s.save();
                            Ok(())
                        }
                        (InputFor::AppFilter,_)=>Ok(()),
                        (InputFor::ArcDir, _) => {
                            self.s.arc_dir = name.clone();
                            self.s.save();
                            Ok(())
                        }
                        _ => Err("Not possible inside an archive".into()),
                    };
                    match res {
                        Ok(()) => self.refresh(),
                        Err(e) => self.dialog = Dialog::Message { title: "Error".into(), text: e },
                    }
                } else if act == 1 || close {
                    self.dialog = Dialog::None;
                } else {
                    self.dialog = Dialog::Input { title, text, purpose, target };
                }
            }
            Dialog::ConfirmDelete { targets } => {
                let mut act = 0;
                let (_, close) = modal(ctx, "del", t, dw, |ui| {
                    dlg_title(ui, "Delete", t);
                    let what = if targets.len() == 1 { format!("\"{}\"", self.drive_target_name(&targets[0]).unwrap_or(&targets[0])) } else { format!("{} items", targets.len()) };
                    let msg = if self.in_drive() {
                        format!("Move {what} to Google Drive Trash?")
                    } else if matches!(self.loc, Loc::Arc { .. }) {
                        format!("Delete {what} from the archive? This cannot be undone.")
                    } else if self.s.undo_delete && self.fs_dir().map(|d| undo::volume_root(&d).is_some()).unwrap_or(false) {
                        format!("Delete {what}? You can bring it back with Undo (L3) until ArchComp is closed.")
                    } else {
                        format!("Permanently delete {what}? This cannot be undone.")
                    };
                    ui.label(egui::RichText::new(msg).size(15.0).color(t.text));
                    ui.add_space(6.0);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if flat_button(ui, "DELETE", Color32::from_rgb(0xE5, 0x57, 0x57)) {
                            act = 2;
                        }
                        if flat_button(ui, "CANCEL", t.accent) {
                            act = 1;
                        }
                    });
                });
                if act == 2 && self.in_drive() {
                    self.dialog = Dialog::None;
                    self.drive_trash(&targets);
                } else if act == 2 && matches!(self.loc, Loc::Arc { .. }) {
                    self.dialog = Dialog::None;
                    let inner = self.inner_paths(&targets);
                    self.run_edit(edit::Edit::Delete(inner));
                } else if act == 2 {
                    self.dialog = Dialog::None;
                    let paths = self.targets_paths(&targets);
                    self.multi = false;
                    self.sel.clear();
                    let keep = self.s.undo_delete;
                    self.run("Deleting", "Deleting:", true, move |p| {
                        if keep {
                            // move to the volume's trash so Undo can restore it
                            p.total.store(paths.len() as u64, Ordering::Relaxed);
                            let mut moves = vec![];
                            let mut gone = vec![];
                            for s in &paths {
                                if p.cancel.load(Ordering::Relaxed) {
                                    break;
                                }
                                p.set_name(&s.file_name().map(|x| x.to_string_lossy().to_string()).unwrap_or_default());
                                match undo::slot(s) {
                                    Some(t) if std::fs::create_dir_all(t.parent().unwrap()).is_ok() && std::fs::rename(s, &t).is_ok() => moves.push((s.clone(), t)),
                                    _ => gone.push(s.clone()),
                                }
                                p.add(1);
                            }
                            let n = moves.len();
                            undo::record("Delete", moves);
                            let m = if gone.is_empty() {
                                0
                            } else {
                                match ops::delete(&gone, p) {
                                    Ok(n) => n,
                                    Err(_) if rootfs::on() => rootfs::delete(&gone).map(|_| gone.len())?,
                                    Err(e) => return Err(e),
                                }
                            };
                            return Ok((format!("{} item(s) deleted", n + m), None));
                        }
                        match ops::delete(&paths, p) {
                            Ok(n) => Ok((format!("{n} item(s) deleted"), None)),
                            Err(_) if rootfs::on() => rootfs::delete(&paths).map(|_| (format!("{} item(s) deleted (root)", paths.len()), None)),
                            Err(e) if e == "cancelled" => Ok(("Operation cancelled".into(), None)),
                            Err(e) => Err(e),
                        }
                    });
                } else if act == 1 || close {
                    self.dialog = Dialog::None;
                }
            }
            Dialog::Info(info) => {
                let mut ok = false;
                let (_, close) = modal(ctx, "info", t, dw, |ui| {
                    dlg_title(ui, "Properties", t);
                    ui.add(egui::Label::new(egui::RichText::new(&info.name).size(16.0).color(t.text).strong()).wrap());
                    ui.add_space(6.0);
                    let extra = info.extra.lock().map(|e| e.clone()).unwrap_or_default();
                    egui::ScrollArea::vertical().max_height(screen.height() * 0.6).show(ui, |ui| {
                        egui::Grid::new("inforows").num_columns(2).spacing(vec2(12.0, 8.0)).min_col_width(96.0).show(ui, |ui| {
                            let mut rows = info.rows.clone();
                            for (k, v) in extra {
                                if let Some(r) = rows.iter_mut().find(|r| r.0 == k) {
                                    r.1 = v;
                                } else {
                                    rows.push((k, v));
                                }
                            }
                            for (k, v) in rows {
                                ui.label(egui::RichText::new(k).size(14.0).color(t.sub));
                                ui.add(egui::Label::new(egui::RichText::new(v).size(14.0).color(t.text)).wrap().selectable(true));
                                ui.end_row();
                            }
                        });
                    });
                    ui.add_space(6.0);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if flat_button(ui, "OK", t.accent) {
                            ok = true;
                        }
                    });
                });
                if ok || close {
                    info.cancel.store(true, Ordering::Relaxed);
                    self.dialog = Dialog::None;
                }
            }
            Dialog::About => {
                let mut ok = false;
                let mut lic = false;
                let (_, close) = modal(ctx, "about", t, dw, |ui| {
                    ui.horizontal(|ui| {
                        let (r, _) = ui.allocate_exact_size(vec2(48.0, 48.0), Sense::hover());
                        icons::file_icon(ui.painter(), r, FileIcon::Archive, "", t.folder, t.dark);
                        ui.add_space(12.0);
                        ui.vertical(|ui| {
                            ui.label(egui::RichText::new("ArchComp").size(20.0).color(t.text).strong());
                            ui.label(egui::RichText::new(format!("Version {}", self.version)).size(14.0).color(t.sub));
                        });
                    });
                    ui.add_space(8.0);
                    ui.label(
                        egui::RichText::new("Archive manager written in Rust.\n\nCreate: 7z, zip, tar, tar.gz, tar.bz2, tar.xz, tar.lz4, gzip, bzip2, xz, lz4\nOpen: the above plus RAR (RAR4/RAR5, incl. encrypted), tar.zst / zst, apk, jar, epub and other zip-based files")
                            .size(14.5)
                            .color(t.text),
                    );
                    ui.add_space(6.0);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if flat_button(ui, "OK", t.accent) {
                            ok = true;
                        }
                        if flat_button(ui, "OPEN SOURCE", t.accent) {
                            lic = true;
                        }
                    });
                });
                if lic {
                    self.dialog = Dialog::None;
                    self.screen = Screen::Settings;
                    self.settings_page = 9;
                } else if ok || close {
                    self.dialog = Dialog::None;
                }
            }
            Dialog::Message { title, text: msg } => {
                let mut ok = false;
                let (_, close) = modal(ctx, "msg", t, dw, |ui| {
                    dlg_title(ui, &title, t);
                    ui.add(egui::Label::new(egui::RichText::new(&msg).size(15.0).color(t.text)).wrap());
                    ui.add_space(6.0);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if flat_button(ui, "OK", t.accent) {
                            ok = true;
                        }
                    });
                });
                if ok || close {
                    self.dialog = Dialog::None;
                }
            }
            Dialog::Choice { title, options, sel, purpose } => {
                let mut pick = None;
                let (_, close) = modal(ctx, "choice", t, dw, |ui| {
                    dlg_title(ui, &title, t);
                    ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
                    egui::ScrollArea::vertical().max_height(screen.height() * 0.7).show(ui, |ui| {
                        for (k, o) in options.iter().enumerate() {
                            let (r, resp) = ui.allocate_exact_size(vec2(dw, 46.0), Sense::click());
                            press(ui, &resp, r, t);
                            radio(ui.painter(), pos2(r.left() + 12.0, r.center().y), k == sel, t);
                            text(ui.painter(), pos2(r.left() + 36.0, r.center().y - 9.5), o, 16.0, t.text, dw - 40.0, false);
                            if resp.clicked() || nav_item(ui, r).activate {
                                pick = Some(k);
                            }
                        }
                    });
                    ui.add_space(8.0);
                });
                if let Some(k) = pick {
                    let k8 = k as u8;
                    match purpose {
                        ChoiceFor::Theme => self.s.theme = k8,
                        ChoiceFor::View => self.s.view = k8,
                        ChoiceFor::Font => self.s.font = k8,
                        ChoiceFor::Sort => self.s.sort = k8,
                        ChoiceFor::Overwrite => self.s.overwrite = k8,
                        ChoiceFor::Level7z => self.s.level_7z = k,
                        ChoiceFor::LevelZip => self.s.level_zip = k,
                        ChoiceFor::ExtOpen => self.s.ext_open = k8,
                        ChoiceFor::ArcOpen => self.s.arc_open = k8,
                        ChoiceFor::FileOpen => self.s.file_open = k8,
                        ChoiceFor::BackAction => self.s.back_action = k8,
                        ChoiceFor::BarColor => self.s.bar_color = k8,
                        ChoiceFor::ExtractConflict => {
                            if let Some(mut d) = self.pending_extract.take() {
                                d.overwrite = k8;
                                d.asked = true;
                                self.dialog = Dialog::None;
                                self.start_extract(*d);
                            }
                            return;
                        }
                        ChoiceFor::ArcColor => self.s.arc_color = k8,
                        ChoiceFor::PlaceColor => self.s.place_color = k8,
                        ChoiceFor::ZipCharset => {
                            self.s.zip_cs = k8;
                            self.arc = None;
                        }
                    }
                    self.s.save();
                    self.refresh();
                    self.dialog = Dialog::None;
                } else if close {
                    self.dialog = Dialog::None;
                }
            }
            Dialog::ViewBox => {
                // View / Sort box: two rows of icon tiles, selected one underlined
                let bw = 263.0_f32.min(screen.width() - 8.0);
                let bh = 200.0;
                let pop = self.pop_geom(ctx, "viewbox", "viewbox", screen.right() - bw, bw, bh, false);
                let mut pick: Option<u8> = None;
                let m = egui::Modal::new(Id::new("viewbox"))
                    .backdrop_color(Color32::from_black_alpha(1))
                    .area(egui::Modal::default_area(Id::new("viewbox")).anchor(Align2::LEFT_TOP, pop.pos - screen.min).constrain(false))
                    .frame(egui::Frame::NONE)
                    .show(ctx, |ui| {
                        pop_begin(ui, &pop, bw, t.bar, false);
                        let (r, _) = ui.allocate_exact_size(vec2(bw, bh), Sense::hover());
                        let pw = (bw - 14.0) / 5.0;
                        let tiles: [[(&str, &str, bool, u8); 5]; 2] = [
                            [
                                ("detailed", "Detailed", self.s.view == 0, 0),
                                ("compact", "Compact", self.s.view == 1, 1),
                                ("grid", "Grid", self.s.view == 2, 2),
                                ("", "", false, 255),
                                ("hidden", "Hidden", self.s.hidden, 3),
                            ],
                            [
                                ("name", "Name", self.s.sort == 0, 10),
                                ("size", "Size", self.s.sort == 2, 12),
                                ("date", "Date", self.s.sort == 3, 13),
                                ("type", "Type", self.s.sort == 1, 11),
                                ("desc", "Desc", self.s.desc, 20),
                            ],
                        ];
                        for (row, title, top) in [(0usize, "View", 0.0f32), (1, "Sort", 98.0)] {
                            ui.painter().text(pos2(r.left() + 8.0, r.top() + top + 8.0), Align2::LEFT_TOP, title, FontId::proportional(16.0), t.bar_fg);
                            for (k, (icon, label, on, code)) in tiles[row].iter().enumerate() {
                                if *code == 255 {
                                    continue;
                                }
                                let cx = r.left() + 7.0 + pw * (k as f32 + 0.5);
                                let cell = Rect::from_center_size(pos2(cx, r.top() + top + 62.0), vec2(pw, 66.0));
                                let resp = ui.interact(cell, Id::new(("vb", row, k)), Sense::click());
                                let ic = pos2(cx, r.top() + top + 52.0);
                                if resp.is_pointer_button_down_on() {
                                    ui.painter().circle_filled(ic, 29.0, t.pressc);
                                }
                                icons::tile_icon(ui.painter(), ic, 26.0, icon, t.bar_fg);
                                if *on {
                                    ui.painter().rect_filled(Rect::from_center_size(pos2(cx, r.top() + top + 73.5), vec2(39.0, 5.0)), 0.0, t.accent);
                                }
                                ui.painter().text(pos2(cx, r.top() + top + 86.0), Align2::CENTER_CENTER, *label, FontId::proportional(11.5), t.bar_fg);
                                let hit = nav_item(ui, cell);
                                if resp.clicked() || hit.activate {
                                    pick = Some(*code);
                                }
                            }
                        }
                    });
                if let Some(c) = pick {
                    match c {
                        0..=2 => self.s.view = c,
                        3 => self.s.hidden = !self.s.hidden,
                        10 => self.s.sort = 0,
                        11 => self.s.sort = 1,
                        12 => self.s.sort = 2,
                        13 => self.s.sort = 3,
                        20 => self.s.desc = !self.s.desc,
                        _ => {}
                    }
                    self.s.save();
                    self.refresh();
                } else if m.should_close() {
                    self.dialog = Dialog::None;
                }
            }
            Dialog::ConfirmCancel => {
                let mut act = 0;
                let (_, close) = modal(ctx, "ccancel", t, dw, |ui| {
                    dlg_title(ui, "Stop operation?", t);
                    ui.label(egui::RichText::new("The current operation will be stopped and partially written files removed.").size(15.0).color(t.text));
                    ui.add_space(6.0);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if flat_button(ui, "STOP", t.accent) {
                            act = 2;
                        }
                        if flat_button(ui, "CONTINUE", t.accent) {
                            act = 1;
                        }
                    });
                });
                if act == 2 {
                    if let Some(r) = &self.running {
                        r.prog.cancel.store(true, Ordering::Relaxed);
                    }
                    self.dialog = Dialog::None;
                } else if act == 1 || close {
                    self.dialog = Dialog::None;
                }
            }
        }
    }

    pub(super) fn progress(&mut self, ctx: &egui::Context, t: &Theme) {
        let Some(run) = &mut self.running else { return };
        ctx.request_repaint_after(Duration::from_millis(100));
        let frac = run.prog.fraction();
        let name = run.prog.current.lock().map(|s| s.clone()).unwrap_or_default();
        let screen = ctx.content_rect();
        let mut cancel = false;
        if run.hidden {
            egui::Area::new(Id::new("bgprog")).order(egui::Order::Foreground).fixed_pos(pos2(screen.left(), screen.bottom() - 40.0)).show(ctx, |ui| {
                let (r, resp) = ui.allocate_exact_size(vec2(screen.width(), 40.0), Sense::click());
                let p = ui.painter();
                p.rect_filled(r, 0.0, t.bar);
                p.rect_filled(Rect::from_min_size(r.min, vec2(r.width() * frac, 3.0)), 0.0, t.accent);
                text(p, pos2(r.left() + 16.0, r.center().y - 8.0), &format!("{} — {:.0}%  (tap to show)", run.title, frac * 100.0), 14.0, t.bar_fg, r.width() - 32.0, false);
                if resp.clicked() {
                    run.hidden = false;
                }
            });
            return;
        }
        let dw = (screen.width() - 56.0).min(400.0);
        let mut hide = false;
        let mut keep = run.keep_on;
        egui::Modal::new(Id::new("progress")).backdrop_color(Color32::from_black_alpha(130)).frame(dialog_frame(t)).show(ctx, |ui| {
            ui.set_width(dw);
            ui.spacing_mut().item_spacing = vec2(0.0, 4.0);
            dlg_title(ui, &run.title, t);
            ui.label(egui::RichText::new(&run.caption).size(14.0).color(t.sub));
            let (r, _) = ui.allocate_exact_size(vec2(dw, 40.0), Sense::hover());
            let g = layout(ui.painter(), &name, 14.5, t.text, dw - 70.0, 2);
            ui.painter().galley(r.min + vec2(8.0, 0.0), g, t.text);
            ui.painter().text(pos2(r.right(), r.center().y), Align2::RIGHT_CENTER, format!("{:.0}%", frac * 100.0), FontId::proportional(15.0), t.text);
            let (br, _) = ui.allocate_exact_size(vec2(dw, 14.0), Sense::hover());
            let bar = Rect::from_center_size(br.center(), vec2(dw, 4.0));
            ui.painter().rect_filled(bar, 2.0, t.accent.gamma_multiply(0.25));
            ui.painter().rect_filled(Rect::from_min_size(bar.min, vec2(dw * frac, 4.0)), 2.0, t.accent);
            check_row(ui, &mut keep, "Keep the screen on", t);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if flat_button(ui, "CANCEL", t.accent) {
                    cancel = true;
                }
                if flat_button(ui, "BACKGROUND", t.accent) {
                    hide = true;
                }
            });
        });
        if keep != run.keep_on {
            run.keep_on = keep;
            keep_screen_on(keep);
        }
        if hide {
            run.hidden = true;
        }
        if cancel {
            if self.s.confirm_cancel {
                self.dialog = Dialog::ConfirmCancel;
            } else {
                run.prog.cancel.store(true, Ordering::Relaxed);
            }
        }
    }

    pub(super) fn toast_ui(&mut self, ctx: &egui::Context, t: &Theme) {
        let Some((msg, until)) = &self.toast else { return };
        if Instant::now() > *until {
            self.toast = None;
            return;
        }
        ctx.request_repaint_after(Duration::from_millis(200));
        let screen = ctx.content_rect();
        egui::Area::new(Id::new("toast")).order(egui::Order::Tooltip).interactable(false).anchor(Align2::CENTER_BOTTOM, vec2(0.0, -96.0)).show(ctx, |ui| {
            let p = ui.painter().clone();
            let g = layout(&p, msg, 14.5, Color32::WHITE, (screen.width() - 80.0).min(420.0), 3);
            let (r, _) = ui.allocate_exact_size(g.size() + vec2(32.0, 20.0), Sense::hover());
            p.rect_filled(r, 18.0, if t.dark { Color32::from_rgb(0x60, 0x60, 0x60) } else { Color32::from_rgb(0x32, 0x32, 0x32) });
            p.galley(r.min + vec2(16.0, 10.0), g, Color32::WHITE);
        });
    }

    // ------------------------------------------------------------ settings
    pub(super) fn load_file_icons(&self) {
        let embedded: [&[u8]; 6] = [include_bytes!("../assets/pdf.png"), include_bytes!("../assets/music.png"), include_bytes!("../assets/video.png"), include_bytes!("../assets/document.png"), include_bytes!("../assets/txt.png"), include_bytes!("../assets/document.png")];
        let mut textures = icons::FILE_TEX.lock().unwrap();
        textures.clear();
        for k in 0..6 {
            let bytes = std::fs::read(&self.s.file_icons[if k==5{3}else{k}]).ok();
            let decoded = bytes.as_deref().and_then(|b| image::load_from_memory(b).ok()).or_else(|| image::load_from_memory(embedded[k]).ok()).unwrap();
            let rgba = normalize_file_icon(&decoded);
            let size = [rgba.width() as usize, rgba.height() as usize];
            let original = egui::ColorImage::from_rgba_unmultiplied(size, rgba.as_raw());
            let mut shade = Vec::new(); let mut white = Vec::new();
            for pixel in rgba.pixels() {
                let [r,g,b,a] = pixel.0;
                let hi = r.max(g).max(b); let lo = r.min(g).min(b);
                // Keep white artwork separate so a color change preserves the glyph.
                let glyph = hi.saturating_sub(lo) < 28 && lo > 210 && k < 3;
                let lum = ((r as u16 + g as u16 + b as u16)/3).max(hi as u16 * 3 / 4).min(255) as u8;
                shade.extend_from_slice(&[lum,lum,lum,if glyph { 0 } else { a }]);
                white.extend_from_slice(&[r,g,b,if glyph { a } else { 0 }]);
            }
            for (layer, img) in [original, egui::ColorImage::from_rgba_unmultiplied(size,&shade),egui::ColorImage::from_rgba_unmultiplied(size,&white)].into_iter().enumerate() {
                textures.push(self.ctx.load_texture(format!("file-default-{k}-{layer}"),img,egui::TextureOptions::LINEAR));
            }
        }
        drop(textures);self.load_extra_icons();
    }

    pub(super) fn load_extra_icons(&self){
        let mut art=icons::CUSTOM_ART.lock().unwrap();art.clear();
        for (k,path) in self.s.art_icons.iter().enumerate(){
            let Some(image)=std::fs::read(path).ok().and_then(|b|image::load_from_memory(&b).ok()) else{art.push(None);continue;};
            let image=if k<3{normalize_file_icon(&image)}else{image.thumbnail(256,256).to_rgba8()};
            let size=[image.width() as usize,image.height() as usize];let mut shade=Vec::new();let mut white=Vec::new();
            for pixel in image.pixels(){let [r,g,b,a]=pixel.0;let hi=r.max(g).max(b);let lo=r.min(g).min(b);let glyph=hi-lo<28 && lo>210;let lum=((r as u16+g as u16+b as u16)/3) as u8;
                shade.extend_from_slice(&[lum,lum,lum,if glyph{0}else{a}]);white.extend_from_slice(&[r,g,b,if glyph{a}else{0}]);}
            art.push(Some([self.ctx.load_texture(format!("custom-art-{k}-tint"),egui::ColorImage::from_rgba_unmultiplied(size,&shade),egui::TextureOptions::LINEAR),self.ctx.load_texture(format!("custom-art-{k}-white"),egui::ColorImage::from_rgba_unmultiplied(size,&white),egui::TextureOptions::LINEAR)]));
        }
    }

    pub(super) fn settings_pad(&mut self,p:Pad){
        let p=dpad_of(p);
        if self.focus_bar {
            if matches!(p,Pad::Up|Pad::Down) {
                self.focus_bar=false;
                NAV.with(|n|{let mut n=n.borrow_mut();n.idx=if matches!(p,Pad::Up){n.prev.max(1)-1}else{0};n.moved=true;});
                return;
            }
            if direction_edge(p)==Some(self.s.toolbar_edge^1){self.focus_bar=false;return;}
            match p {
                Pad::A=>{if self.bar_idx==0 {self.focus_bar=false;self.handle_back();}else{self.dialog=Dialog::Menu{anchor:self.bar_rect.right_top(),acts:vec![(Act::BackupPage,true),(Act::RestoreSettings,true)],nav:vec![]};}},
                Pad::Left|Pad::Right=>self.bar_idx=1-self.bar_idx.min(1),
                _=>{}
            }return;
        }
        let (idx,count)=NAV.with(|n|{let n=n.borrow();(n.idx,n.prev.max(1))});
        let boundary=matches!(p,Pad::Up)&&idx==0 || matches!(p,Pad::Down)&&idx+1>=count;
        let side=self.settings_page==0 && direction_edge(p)==Some(self.s.toolbar_edge) && self.s.toolbar_edge>=2;
        if boundary||side {self.focus_bar=true;self.bar_idx=if matches!(p,Pad::Down|Pad::Right){1}else{0};return;}
        nav_pad(p);
    }
    pub(super) fn settings_screen(&mut self, ui: &mut Ui, t: &Theme) {
        const PAGES: [&str; 10] = ["Settings", "General", "Interface", "File list", "Compression", "Root", "Plugins", "Controller", "Back up", "About"];
        let page = self.settings_page.min(9);
        let edge=self.s.toolbar_edge;
        let settings_bar=edge_panel(edge,"sbar").exact_size(self.s.toolbar_size as f32).resizable(false).frame(egui::Frame::new().fill(t.bar)).show(ui,|ui|{
            let r=ui.max_rect();
            let br=Rect::from_center_size(if edge>=2 {pos2(r.center().x,r.bottom()-26.0)}else{pos2(r.left()+28.0,r.center().y)},vec2(48.0,48.0));
            if self.focus_bar && nav_active() && matches!(self.dialog,Dialog::None) && self.bar_idx==0 {focus_fill(ui.painter(),br);}
            if icon_btn(ui,br,"sback",icons::back,t.bar_fg).clicked(){self.handle_back();}
            let mr=Rect::from_center_size(if edge>=2 {pos2(r.center().x,r.top()+26.0)}else{pos2(r.right()-26.0,r.center().y)},vec2(44.0,48.0));
            if self.focus_bar && nav_active() && matches!(self.dialog,Dialog::None) && self.bar_idx==1 {focus_fill(ui.painter(),mr);}
            if icon_btn(ui,mr,"smore",icons::more,t.bar_fg).clicked(){self.dialog=Dialog::Menu{anchor:mr.right_top(),acts:vec![(Act::BackupPage,true),(Act::RestoreSettings,true)],nav:vec![]};}
            if edge<2 {text(ui.painter(),pos2(r.left()+76.0,r.center().y-11.0),i18n::title(PAGES[page as usize]).as_ref(),18.0,t.bar_fg,r.width()-130.0,true);}
            else {
                let title=i18n::title(PAGES[page as usize]);
                let g=layout(ui.painter(),title.as_ref(),17.0,t.bar_fg,r.height()-120.0,1);
                let shape=egui::epaint::TextShape::new(pos2(r.center().x+9.0,r.top()+66.0),g,t.bar_fg).with_angle(std::f32::consts::FRAC_PI_2);
                ui.painter().add(shape);
            }
        });
        self.bar_rect = settings_bar.response.rect;
        let toolbar_focused=self.focus_bar && nav_active() && matches!(self.dialog,Dialog::None);
        if toolbar_focused {nav_set_active(false);}
        egui::CentralPanel::default().frame(egui::Frame::new().fill(t.bg)).show(ui, |ui| {
            egui::ScrollArea::vertical().id_salt(("settings", page)).auto_shrink(false).show(ui, |ui| {
                ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
                let s = self.s.clone();
                let mut changed = false;
                let mut choice: Option<(String, Vec<String>, usize, ChoiceFor)> = None;
                let mut input: Option<(String, String, InputFor)> = None;
                let opts = |a: &[&str]| a.iter().map(|x| x.to_string()).collect::<Vec<_>>();
                nav_suspend(!matches!(self.dialog, Dialog::None));
                match page {
                    0 => {
                        for (title,k) in [("General",1),("Interface",2),("File list",3),("Compression",4),("ROOT",5),("Plugins",6),("Controller",7)] {
                            if cat_row(ui,t,title) {
                                if k==1 {self.general_info=None;}
                                self.settings_page=k;
                            }
                        }
                    }
                    1 => {
                        if self.general_info.is_none() && !self.general_pending {self.general_pending=true;let tx=self.tx.clone();let ctx=self.ctx.clone();std::thread::spawn(move||{let n=pwstore::list().len();let saved=pwstore::has_saved();let _=tx.send(Msg::GeneralInfo(n,saved));ctx.request_repaint();});}
                        if pref(ui, t, "Home folder", &s.home, None) {
                            input = Some(("Home folder".into(), s.home.clone(), InputFor::Home));
                        }
                        #[cfg(target_os = "android")]
                        if pref(ui, t, "Add storage location", "Choose a folder from an Android storage provider", None) {
                            if let Err(e) = platform::saf_pick_folder() { self.toast(e); }
                        }
                        #[cfg(all(target_os = "android", feature = "drive"))]
                        {
                            let (label, description) = if self.drive_connected {
                                ("Disconnect Google Drive", "Remove Google Drive from Storage")
                            } else {
                                ("Connect Google Drive", "Browse and download files from My Drive")
                            };
                            if self.drive_connecting {
                                ui.label(i18n::tr("Connecting to Google Drive…"));
                            } else if pref(ui, t, label, description, None) {
                                match platform::drive_action(if self.drive_connected { "disconnectDrive" } else { "connectDrive" }) {
                                    Ok(()) if self.drive_connected => { self.drive_connected = false; self.drive_upload = None; self.drive_mutation = None; self.drive_cache.clear(); if matches!(self.clip, Some(Clip::Drive(_))) { self.clip = None; } },
                                    Ok(()) => {
                                        self.drive_connecting = true;
                                        self.ctx.request_repaint();
                                    }
                                    Err(error) => self.toast(error),
                                }
                            }
                        }
                        for (uri,name) in self.provider_roots.clone(){
                            if pref(ui,t,&format!("Open selected folder: {name}"),"Browse this folder using its Android permission",None){self.saf_enter(uri.clone());}
                            if pref(ui,t,&format!("Forget folder: {name}"),"Release ArchComp's access to this folder",None){if let Err(e)=platform::saf_forget(&uri){self.toast(e);}self.provider_roots=platform::saf_roots();}
                        }
                        if pref(ui, t, "External archive opening action", EXT_OPEN[s.ext_open as usize], None) {
                            choice = Some(("External archive opening action".into(), opts(&EXT_OPEN), s.ext_open as usize, ChoiceFor::ExtOpen));
                        }
                        if pref(ui, t, "Archive opening action", ARC_OPEN[s.arc_open as usize], None) {
                            choice = Some(("Archive opening action".into(), opts(&ARC_OPEN), s.arc_open as usize, ChoiceFor::ArcOpen));
                        }
                        if pref(ui, t, "File opening action", FILE_OPEN[s.file_open as usize], None) {
                            choice = Some(("File opening action".into(), opts(&FILE_OPEN), s.file_open as usize, ChoiceFor::FileOpen));
                        }
                        if pref(ui, t, "Abort confirmation", "Ask for confirmation before aborting a running process", Some(s.confirm_cancel)) {
                            self.s.confirm_cancel = !s.confirm_cancel;
                            changed = true;
                        }
                        if pref(ui, t, "Overwrite confirmation", "Ask for confirmation before overwriting files", Some(s.overwrite_ask)) {
                            self.s.overwrite_ask = !s.overwrite_ask;
                            changed = true;
                        }
                        if pref(ui, t, "Back button action", BACK_ACTION[s.back_action as usize], None) {
                            choice = Some(("Back button action".into(), opts(&BACK_ACTION), s.back_action as usize, ChoiceFor::BackAction));
                        }
                        if pref(ui, t, "Delete after compression", "Offer to delete source files after compression", Some(s.del_after)) {
                            self.s.del_after = !s.del_after;
                            changed = true;
                        }
                        if pref(ui, t, "Interactive paste", "Use interactive paste mode", Some(s.interactive_paste)) {
                            self.s.interactive_paste = !s.interactive_paste;
                            changed = true;
                        }
                        if pref(ui, t, "Use a folder to store archives", "New archives will be created in the specified folder", Some(s.use_arc_dir)) {
                            self.s.use_arc_dir = !s.use_arc_dir;
                            changed = true;
                        }
                        if pref(ui, t, "Store new archives in", &s.arc_dir, None) {
                            let mut cur = PathBuf::from(&s.arc_dir);
                            while !cur.is_dir() && cur.pop() {}
                            if !cur.is_dir() { cur = cur_dir_of(&self.loc); }
                            self.dialog = Dialog::Pick(Box::new(FolderPick { cur, then: PickFor::ArchiveDirectory }));
                        }
                        if pref(ui, t, "When a file already exists", OVERWRITE_LABELS[s.overwrite as usize], None) {
                            choice = Some(("When a file already exists".into(), opts(&OVERWRITE_LABELS), s.overwrite as usize, ChoiceFor::Overwrite));
                        }
                        if pref(ui, t, "Undo delete", &format!("Recycle Bin: {}. Deleted files are kept here for Undo during this session.", undo::volume_root(&cur_dir_of(&self.loc)).unwrap_or_else(|| PathBuf::from(STORAGE)).join(undo::TRASH).display()), Some(s.undo_delete)) {
                            self.s.undo_delete = !s.undo_delete;
                            changed = true;
                        }
                        if pref(ui, t, "Remember passwords", "Saved passwords are protected by Android Keystore and tried automatically next time", Some(s.remember_pwd)) {
                            self.s.remember_pwd = !s.remember_pwd;
                            changed = true;
                        }
                        let (n,saved)=self.general_info.as_ref().map(|v|(v.0,v.1)).unwrap_or((0,false));
                        if (n > 0 || saved) && pref(ui, t, &format!("Saved passwords: {n}"), "Tap to delete all saved passwords", None) {
                            pwstore::clear();self.general_info=None;
                            self.toast("Saved passwords deleted".into());
                        }
                        if pref(ui, t, "ZIP file name encoding", archive::CHARSETS[s.zip_cs as usize], None) {
                            choice = Some(("ZIP file name encoding".into(), opts(&archive::CHARSETS), s.zip_cs as usize, ChoiceFor::ZipCharset));
                        }

                    }
                    2 => {
                        if pref(ui, t, "Two tabs", "Two file lists in landscape; copy, move and extract between them", Some(s.two_panes)) {
                            self.s.two_panes = !s.two_panes;
                            changed = true;
                        }
                        if let Some(v) = value_pref(ui, t, "Language", &i18n::names(), s.language as usize) { self.s.language = v as u8; changed = true; }
                        if let Some(value) = color_pref(ui, t, "Color theme", &THEME_NAMES, s.theme as usize, None) {
                            self.s.theme = value as u8;
                            changed = true;
                        }
                        if let Some(value) = color_pref(ui, t, "Toolbar color", &BAR_NAMES, s.bar_color as usize, None) {
                            self.s.bar_color = value as u8;
                            changed = true;
                        }
                        if let Some(value) = color_pref(ui, t, "Storage and Favorites window color", &BAR_NAMES, s.storage_window_color as usize, None) {
                            self.s.storage_window_color = value as u8;
                            changed = true;
                        }
                        if let Some(value) = color_pref(ui, t, "File explorer window color", &BAR_NAMES, s.explorer_window_color as usize, None) {
                            self.s.explorer_window_color = value as u8;
                            changed = true;
                        }
                        if let Some(v) = value_pref(ui, t, "File System Icon Theme", &["Custom artwork", "Flat vector"], s.icon_style as usize) { self.s.icon_style = v as u8; changed = true; }
                        let mut folder_names = COLOR_NAMES.to_vec(); folder_names.insert(9,"Default");
                        if let Some(v) = color_pref(ui, t, "Folder icon color", &folder_names, s.folder_color as usize, Some(FileIcon::Folder)) { self.s.folder_color = v as u8; changed = true; }
                        if pref(ui, t, "Floating action button", "Show the + button for creating files and archives", Some(s.fab)) {
                            self.s.fab = !s.fab;
                            changed = true;
                        }
                        if pref(ui, t, "Semi-transparent FAB", "Show a semi-transparent floating action button", Some(s.semi_fab)) { self.s.semi_fab = !s.semi_fab; changed = true; }
                        if let Some(v) = value_pref(ui, t, "List item size", &["Small", "Normal", "Large"], s.item_size as usize) { self.s.item_size = v as u8; changed = true; }
                        let fonts = ["Small", "Normal", "Large"];
if pref(ui, t, "Font size", fonts[s.font as usize], None) {
                            choice = Some(("Font size".into(), opts(&fonts), s.font as usize, ChoiceFor::Font));
                        }
                        if pref(ui, t, "Favorites panel", "Show the Storage and Favorites panel", Some(s.side_panel)) {
                            self.s.side_panel = !s.side_panel;
                            changed = true;
                        }
                        if let Some(v) = value_pref(ui, t, "Background", &["Default", "Dimmed image", "Image"], s.background as usize) { self.s.background = v as u8; changed = true; }
                        if pref(ui, t, "Custom background", if s.background_path.is_empty() { "Select a background image" } else { &s.background_path }, None) {
                            self.dialog = Dialog::Pick(Box::new(FolderPick { cur: PathBuf::from(STORAGE), then: PickFor::Background }));
                        }
                        if pref(ui, t, "Animations", "Use animated transitions", Some(s.animations)) { self.s.animations = !s.animations; changed = true; }
                        if pref(ui, t, "Fast scrolling", "Show a draggable fast-scroll thumb", Some(s.fast_scroll)) { self.s.fast_scroll = !s.fast_scroll; changed = true; }
                        section(ui, "Additional icon colors", t);
                        let kinds = [FileIcon::Pdf, FileIcon::Audio, FileIcon::Video, FileIcon::Doc, FileIcon::Text, FileIcon::Other];
                        let mut colors = COLOR_NAMES.to_vec(); colors.insert(9,"Original");
                        for (k, label) in ["PDF", "Music", "Video", "Document", "Text"].iter().enumerate() {
                            if let Some(v) = color_pref(ui, t, &format!("{label} icon color"), &colors, s.file_colors[k] as usize, Some(kinds[k])) {self.s.file_colors[k]=v as u8;changed=true;}
                        }
                        if let Some(v)=color_pref(ui,t,"Archive icon color",&COLOR_NAMES,s.arc_color as usize,Some(FileIcon::Archive)) {self.s.arc_color=v as u8;changed=true;}
                        if let Some(v)=color_pref(ui,t,"Storage icon color",&COLOR_NAMES,s.place_color as usize,Some(FileIcon::Folder)) {self.s.place_color=v as u8;changed=true;}
                        if let Some(v) = color_pref(ui, t, "Android folder icon color", &COLOR_NAMES, s.provider_color as usize, None) { self.s.provider_color = v as u8; changed = true; }
                        if let Some(v)=color_pref(ui,t,"SD Card icon color",&COLOR_NAMES,s.sd_color as usize,None){self.s.sd_color=v as u8;changed=true;}
                        section(ui, "Custom file icons", t);
                        for (k,label) in ["PDF","Music","Video","Document","Text"].iter().enumerate() {
                            if pref(ui,t,&format!("Custom {label} icon"),if s.file_icons[k].is_empty(){"Browse for a PNG file"}else{&s.file_icons[k]},None) {
                                self.dialog=Dialog::Pick(Box::new(FolderPick{cur:PathBuf::from(STORAGE),then:PickFor::FileIcon(k)}));
                            }
                            if !s.file_icons[k].is_empty() && pref(ui,t,&format!("Reset {label} icon"),"Restore the supplied default icon",None) {self.s.file_icons[k].clear();self.load_file_icons();changed=true;}
                        }
                        for (k,label) in ["ZIP Archive","RAR Archive","7z Archive","Storage","SD Card"].iter().enumerate(){
                            if pref(ui,t,&format!("Custom {label} icon"),if s.art_icons[k].is_empty(){"Browse for a PNG file"}else{&s.art_icons[k]},None){self.dialog=Dialog::Pick(Box::new(FolderPick{cur:PathBuf::from(STORAGE),then:PickFor::FileIcon(k+6)}));}
                            if !s.art_icons[k].is_empty() && pref(ui,t,&format!("Reset {label} icon"),"Restore the supplied default icon",None){self.s.art_icons[k].clear();self.load_extra_icons();changed=true;}
                        }
                        section(ui, "System bars", t);
                        if pref(ui, t, "Hide status bar", "Hide the status bar and bottom navigation indicator", Some(s.sbar == 1)) {
                            self.s.sbar = if s.sbar == 0 { 1 } else { 0 };
                            self.insets_at = None;
                            changed = true;
                        }

                        section(ui, "Layout", t);
                        if pref(ui,t,"Minimize Storage and Favorites","Show only icons while navigating the file window",Some(s.collapse_places)){self.s.collapse_places=!s.collapse_places;changed=true;}
                        if pref(ui,t,"Keep Minimized Panel Open on Tap","Tap a minimized icon to expand; tap outside to minimize",Some(s.touch_expand_places)){self.s.touch_expand_places=!s.touch_expand_places;self.places_pinned=false;changed=true;}
                        if let Some(v) = value_pref(ui, t, "Toolbar position", &EDGE_NAMES, s.toolbar_edge as usize) { self.s.toolbar_edge = v as u8; changed = true; }
                        if let Some(v) = value_pref(ui, t, "Storage and Favorites position", &EDGE_NAMES, s.storage_edge as usize) { self.s.storage_edge = v as u8; changed = true; }
                        if let Some(v) = value_pref(ui, t, "File window position", &EDGE_NAMES, (s.storage_edge ^ 1) as usize) { self.s.storage_edge = v as u8 ^ 1; changed = true; }
                        section(ui,"Toolbar and Window Sizes",t);
                        changed|=size_pref(ui,t,"Toolbar Size",&mut self.s.toolbar_size,40..=96," dp");
                        changed|=size_pref(ui,t,"Storage and Favorites Width",&mut self.s.places_width,15..=65,"%");
                        changed|=size_pref(ui,t,"Storage and Favorites Height",&mut self.s.places_height,15..=65,"%");
                        let mut width=100-self.s.places_width;if size_pref(ui,t,"Files Window Width",&mut width,35..=85,"%"){self.s.places_width=100-width;changed=true;}
                        let mut height=100-self.s.places_height;if size_pref(ui,t,"Files Window Height",&mut height,35..=85,"%"){self.s.places_height=100-height;changed=true;}
                        changed|=size_pref(ui,t,"Two Tabs Split",&mut self.s.pane_split,25..=75,"%");
                        if pref(ui,t,"Reset Toolbar and Window Layout","Toolbar Top, Storage and Favorites Left, Files Right, default sizes",None){self.s.reset_layout();self.places_pinned=false;changed=true;}

                    }
                    3 => {
                        let sorts = ["Name", "Type", "Size", "Date"];
                        if pref(ui, t, "Sort files by", sorts[s.sort as usize], None) { choice = Some(("Sort files by".into(), opts(&sorts), s.sort as usize, ChoiceFor::Sort)); }
                        if pref(ui, t, "Sort order", "Sort in descending order", Some(s.desc)) { self.s.desc = !s.desc; changed = true; }
                        if pref(ui, t, "Show \"..\"", "Navigate up in the directory tree", Some(s.updir)) { self.s.updir = !s.updir; changed = true; }
                        if pref(ui, t, "Show hidden files", "Show files and folders whose names start with a dot", Some(s.hidden)) { self.s.hidden = !s.hidden; changed = true; }
                        let views = ["Detailed", "Compact", "Grid"];
                        if pref(ui, t, "List mode", views[s.view as usize], None) { choice = Some(("List mode".into(), opts(&views), s.view as usize, ChoiceFor::View)); }
                        if pref(ui, t, "Show size", "Show file size", Some(s.show_size)) { self.s.show_size = !s.show_size; changed = true; }
                        if pref(ui, t, "Show date", "Show file last modification date", Some(s.show_date)) { self.s.show_date = !s.show_date; changed = true; }
                        if s.show_date {
                            if pref(ui, t, "Show time", "Show file last modification time", Some(s.show_time)) { self.s.show_time = !s.show_time; changed = true; }
                        } else { pref_dim(ui, t, "Show time", "Enable Show date first", true); }
                        if pref(ui, t, "Thumbnails", "Show image thumbnails", Some(s.thumbs)) { self.s.thumbs = !s.thumbs; changed = true; }
                        if pref(ui, t, "PDF Thumbnails", "Show the first page of PDF documents", Some(s.pdf_thumbs)) { self.s.pdf_thumbs = !s.pdf_thumbs; changed = true; }
                        if pref(ui, t, "Video Thumbnails", "Show video previews", Some(s.video_thumbs)) { self.s.video_thumbs = !s.video_thumbs; changed = true; }
                        if pref(ui, t, "Album Art", "Show album cover art of music files", Some(s.album_art)) { self.s.album_art = !s.album_art; changed = true; }
                        if pref(ui, t, "APK file icons", "Show application icons for APK files", Some(s.apk_icons)) { self.s.apk_icons = !s.apk_icons; changed = true; }
                        if pref(ui, t, "Thumbnails in archives", "Preview entries up to 10 MB in ZIP, 7z and TAR archives up to 128 MB", Some(s.archive_thumbs)) { self.s.archive_thumbs = !s.archive_thumbs; changed = true; }
                        if pref(ui, t, "Square thumbnails", "Crop thumbnail previews to a square", Some(s.square_thumbs)) { self.s.square_thumbs = !s.square_thumbs; changed = true; }
                    }
                    4 => {
                        if pref(ui, t, "Direct open files from archives", "Open small text and image entries directly in the built-in viewer", Some(s.direct_open)) { self.s.direct_open = !s.direct_open; changed = true; }
                        if pref(ui, t, "7z compression level", archive::LEVELS[s.level_7z], None) {
                            choice = Some(("7z compression level".into(), opts(&archive::LEVELS), s.level_7z, ChoiceFor::Level7z));
                        }
                        if pref(ui, t, "ZIP compression level", archive::LEVELS[s.level_zip], None) {
                            choice = Some(("ZIP compression level".into(), opts(&archive::LEVELS), s.level_zip, ChoiceFor::LevelZip));
                        }
                        if pref(ui, t, "Default character encoding", archive::CHARSETS[s.zip_cs as usize], None) { choice = Some(("Default character encoding".into(), opts(&archive::CHARSETS), s.zip_cs as usize, ChoiceFor::ZipCharset)); }
                        let cores: Vec<String> = ["Automatic","1","2","4","6","8","16"].iter().map(|s|s.to_string()).collect();
let core_refs: Vec<&str> = cores.iter().map(String::as_str).collect();
if let Some(v) = value_pref(ui, t, "Parallelism", &core_refs, [0,1,2,4,6,8,16].iter().position(|n|*n==s.parallelism).unwrap_or(0)) { self.s.parallelism = [0,1,2,4,6,8,16][v]; changed = true; }
                        if pref(ui, t, "Force allow all compression levels", "Allow Ultra compression without the default memory limit", Some(s.force_levels)) { self.s.force_levels = !s.force_levels; changed = true; }
                        if let Some(v) = value_pref(ui, t, "7z archive compression method", &["LZMA", "LZMA2 (!! not recommended)", "FastLZMA2", "ZSTD (!! not supported by original 7zip)", "PPMd", "BZip2"], s.method_7z as usize) { self.s.method_7z=v as u8;changed=true; }
                        if pref(ui, t, "7z archive solid mode", "Smaller 7z archives by default", Some(s.solid)) {
                            self.s.solid = !s.solid;
                            changed = true;
                        }
                        if pref(ui, t, "Combine operations by pipe", "Open tar.gz and other compressed tar files as one archive", Some(s.combine_pipe)) { self.s.combine_pipe = !s.combine_pipe; changed = true; }
                        section(ui, "Encryption", t);
                        if let Some(v) = value_pref(ui,t,"ZIP encryption", &["AES-256", "ZipCrypto (legacy compatibility)"],s.zip_encryption as usize) { self.s.zip_encryption=v as u8; changed=true; }
                        if pref(ui,t,"Encrypt 7z file names","Hide the archive listing when a password is used",Some(s.encrypt_names)) { self.s.encrypt_names=!s.encrypt_names; changed=true; }
                    }
                    5 => {
                        if let Some(v) = value_pref(ui, t, "Type of root access", &["SU", "Shizuku (rish)"], s.root_type as usize) { self.s.root_type = v as u8; changed = true; }
                        if pref(ui, t, "Use for Android/[data|obb]", "Use the selected privileged backend for Android/data and Android/obb", Some(s.root_data)) { self.s.root_data = !s.root_data; changed = true; }
                        if pref(ui, t, "File operations", "Use the selected backend when normal file access is denied", Some(s.root)) { self.s.root = !s.root; changed = true; }
                        if pref(ui, t, "Fix SELinux context", "Restore the default SELinux context after privileged copies to /data, /system or /sys", Some(s.fix_context)) { self.s.fix_context = !s.fix_context; changed = true; }

                    }
                    6 => { pref(ui, t, "No plugins needed", "Everything is built in, nothing else to install", None); }
                    7 => {
                        section(ui, "Controller", t);
                        for (k,name) in CONTROL_NAMES.iter().enumerate() {
                            if let Some(v)=value_pref(ui,t,name,&PAD_NAMES,s.bindings[k] as usize){self.s.bindings[k]=v as u8;changed=true;}
                        }
                        if pref(ui,t,"Reset controller inputs","Restore the default controls",None){self.s.bindings=(0..PAD_ACTIONS.len() as u8).collect();changed=true;}
                        section(ui,"Controller guide",t);

                        for (b, what) in [
                            ("A", "Open a folder, or the short menu: install, view, extract to ./name, test, compress"),
                            ("X", "More: compress, properties, copy, cut, delete, rename, share. After Copy or Cut, X pastes"),
                            ("Start", "Open Settings / About / Exit menu"),
                            ("Select", "Open New file / folder / archive"),
                            ("Y", "Select an item; hold Y while moving to select every item the cursor passes over. B leaves selection"),
                            ("L3 / R3", "Undo / redo"),
                            ("Right stick", "Scroll fast; the further you push, the faster"),
                            ("X in the side panel", "Remove the selected favorite"),
                        ] {
                            pref(ui, t, b, what, None);
                        }
                    }
                    8 => self.backups_screen(ui,t),
                    _ => {
                        // About (from the Start / ⋮ menu)
                        let w = ui.available_width();
                        let p = ui.painter().clone();
                        let logo = self.logo(ui.ctx());
                        let (hr, _) = ui.allocate_exact_size(vec2(w, 104.0), Sense::hover());
                        nav_item(ui, hr);
                        p.image(logo.id(), Rect::from_min_size(pos2(hr.left() + 16.0, hr.top() + 20.0), vec2(64.0, 64.0)), Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
                        text(&p, pos2(hr.left() + 96.0, hr.top() + 28.0), "ArchComp", 22.0, t.text, w - 110.0, true);
                        text(&p, pos2(hr.left() + 96.0, hr.top() + 58.0), &format!("Version {}", self.version), 15.0, t.sub, w - 110.0, false);
                        pref(ui, t, "Archive manager written in Rust", "No ads, no tracking. Pure Rust, no Java", None);
                        pref(ui, t, "Creates", "7z, zip, tar, tar.gz, tar.bz2, tar.xz, tar.zst, tar.lz, tar.lz4, gzip, bzip2, xz, zstd, lzip, lz4", None);
                        pref(ui, t, "Opens", "All of the above, RAR 4/5, ZIPX, ISO, CAB, ARJ, LZH, CPIO, DEB, RPM, XAR, WIM, CHM, DMG, ALZ, EGG, .Z, LZMA, FAT/NTFS images, split .001 sets, APK/APKS/XAPK/APKM", None);
                        pref(ui, t, "Package", "org.archcomp.archbox", None);
                        section(ui, "Open Source", t);
                        for (name, who, lic, site) in LICENSES {
                            let mut body = String::new();
                            if !who.is_empty() {
                                body.push_str(&format!("Author:  {who}\n"));
                            }
                            body.push_str(&format!("License: {lic}"));
                            if !site.is_empty() {
                                body.push_str(&format!("\nSite:  {site}"));
                            }
                            let g = layout(&p, &body, 14.5, t.sub, w - 32.0, 6);
                            let (r, _) = ui.allocate_exact_size(vec2(w, 30.0 + g.size().y + 14.0), Sense::hover());
                            text(&p, pos2(r.left() + 16.0, r.top() + 6.0), &format!("<{name}>"), 15.5, t.text, w - 32.0, false);
                            p.galley(pos2(r.left() + 16.0, r.top() + 30.0), g, t.sub);
                            nav_item(ui, r);
                        }
                    }
                }
                nav_suspend(false);
                ui.add_space(30.0);
                if changed {
                    self.s.save();
                    if page==3 || self.s.item_size!=s.item_size || self.s.font!=s.font {self.refresh();}
                }
                if let Some((title, options, sel, purpose)) = choice {
                    self.dialog = Dialog::Choice { title, options, sel, purpose };
                }
                if let Some((title, text, purpose)) = input {
                    self.menu_open_time = ui.input(|i| i.time);
                    self.dialog = Dialog::Input { title, text, purpose, target: String::new() };
                }
            });
        });
        if toolbar_focused {nav_set_active(true);}
        let ctx = ui.ctx().clone();
        self.dialogs(&ctx, t);
    }
}

