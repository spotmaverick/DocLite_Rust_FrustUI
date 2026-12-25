//! Views of the DocLite 0.47 shell: title bar with document tabs, ribbon
//! tabs and panels, workspace, find bar, status bar and dialogs.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use frust::{
    Align, Alignment, AnyView, Color, CrossAxisAlignment, CursorIcon, DragStartBehavior, EdgeInsets,
    GestureDetector, OverlayAlign, OverlayPlacement, OverlaySide, Padding, SizedBox, Stack,
    StrokedIconSource, View, WindowCommand, any, colored_box, column, container, divider,
    mouse_region, overlay_portal, push_window_command, row, scroll_view, shortcuts,
    window_drag_region,
};
use frust_markdown_editor::{BlockKind, ColumnAlign, Command, Event, TextAlign, markdown_editor};

use crate::app::{
    APP_VERSION, CompareSide, ExportKind, MAX_SPLIT, MIN_SPLIT, RIBBON_CAPTION_HEIGHT,
    RIBBON_CONTENT_HEIGHT, RIBBON_GROUP_MIN_WIDTH, RibbonOptions, RibbonResize, SplitAxis, State,
};
use crate::i18n::{Lang, t};
use crate::icons;
use crate::model::{
    Dialog, DocMode, FormulaDialog, MermaidDialog, PasteMode, Popup, PrintRangeMode, Tab,
};
use crate::theme::{self, Appearance, Palette};

type FontWeight = frust::authoring::text::FontWeight;

/// Runs an editor command from the ribbon and gives the keyboard focus back
/// to the document, matching 0.47's `run()` (which calls `view.focus()` after
/// every toolbar action). Without this a ribbon click blurs the editor and
/// the user has to click back into the page before typing.
fn run_cmd(s: &mut State, command: Command) {
    let doc = s.doc_mut();
    doc.editor.execute(command);
    doc.editor.execute(Command::Focus);
}

// ---------------------------------------------------------------------------
// Root
// ---------------------------------------------------------------------------

pub fn root(state: &mut State) -> impl View<State> {
    let pal = theme::palette(state.appearance);

    let mut children: Vec<AnyView<State>> = vec![any(title_bar(state, &pal)), any(ribbon(state, &pal))];
    if state.find.open {
        children.push(any(find_bar(state, &pal)));
    }
    let editor_bg = pal.editor_bg;
    let workspace_view = workspace(state, &pal);

    let main = column()
        .cross_axis(CrossAxisAlignment::Stretch)
        .children(children)
        .flex(1, container(workspace_view).fill(editor_bg))
        .child(any(status_bar(state, &pal)));

    let editor_overlay: Option<AnyView<State>> = if state.formula_edit.is_some() {
        Some(any(Padding(
            inset(0.0, 222.0, 0.0, 0.0),
            formula_editor_layer(state, &pal),
        )))
    } else if state.mermaid_edit.is_some() {
        Some(any(Padding(
            inset(0.0, 206.0, 0.0, 0.0),
            mermaid_editor_layer(state, &pal),
        )))
    } else {
        None
    };
    // The editor popup is hosted in an interactive overlay surface: every tap
    // inside its rect is consumed by the surface (so clicking the preview or a
    // button never falls through to the light-dismiss hook), while a press
    // outside closes it without activating the document underneath.
    let main = overlay_portal(main)
        .overlay(editor_overlay)
        .placement(
            OverlayPlacement::on(OverlaySide::Top)
                .align(OverlayAlign::End)
                .offset(0.0)
                .flip(false)
                .padding(14.0),
        )
        .on_outside_tap(|s: &mut State| {
            s.formula_edit = None;
            s.mermaid_edit = None;
        })
        .on_escape(|s: &mut State| {
            s.formula_edit = None;
            s.mermaid_edit = None;
        });
    let mut layers: Vec<AnyView<State>> = vec![any(main)];
    if let Some((mx, my)) = state.ribbon_menu {
        layers.push(any(
            GestureDetector(
                colored_box::<State>()
                    .fill(Color::from_rgba8(0, 0, 0, 0))
                    .expand(),
            )
            .on_tap(|s: &mut State| {
                s.ribbon_menu = None;
                s.hover = None;
            }),
        ));
        layers.push(any(FloatingMenuAt {
            x: mx,
            y: my,
            child: ribbon_context_menu(state, &pal),
        }));
    }
    if let Some(dialog) = state.dialog.clone() {
        layers.push(any(scrim(&pal)));
        layers.push(any(dialog_layer(state, &pal, dialog)));
    }
    // The window is created without OS decorations, so Windows draws no
    // resize frame of its own. A transparent top layer turns presses within a
    // few pixels of each edge/corner into the shell's BeginResize command.
    let resizable = frust::use_context::<frust::WindowState>()
        .map(|ws| !ws.maximized && !ws.fullscreen)
        .unwrap_or(true);
    layers.push(any(WindowResizeLayer { enabled: resizable }));
    let root = Stack(layers);

    let shortcuts_view = shortcuts(root)
        .on("Mod+N", "新建", |s: &mut State| s.new_blank())
        .on("Mod+O", "打开", |s: &mut State| s.open_files())
        .on("Mod+S", "保存", |s: &mut State| {
            s.save();
        })
        .on("Mod+Z", "撤销", |s: &mut State| {
            run_cmd(s, Command::Undo);
        })
        .on("Mod+Y", "重做", |s: &mut State| {
            run_cmd(s, Command::Redo);
        })
        .on("Mod+F", "查找", |s: &mut State| {
            s.find.open = true;
            s.popup = Popup::None;
        })
        .on("Mod+H", "替换", |s: &mut State| {
            s.find.open = true;
            s.popup = Popup::None;
        })
        .on("Mod+P", "打印预览", |s: &mut State| s.open_print_preview())
        .on("Mod+W", "关闭页签", |s: &mut State| {
            let i = s.active;
            s.request_close(i);
        })
        .on("Escape", "关闭公式/图形编辑", |s: &mut State| {
            if s.formula_edit.is_some() || s.mermaid_edit.is_some() {
                s.formula_edit = None;
                s.mermaid_edit = None;
            }
        });
    FileDropTarget {
        child: any(shortcuts_view),
        on_drop: Rc::new(|s: &mut State, paths: Vec<std::path::PathBuf>| {
            for path in paths {
                if path.is_file() {
                    s.open_path(path);
                }
            }
        }),
    }
}

// ---------------------------------------------------------------------------
// Window resize frame (undecorated Windows window)
// ---------------------------------------------------------------------------

/// Thickness (logical px) of the invisible edge strips that begin a window
/// resize, and the corner square where two edges meet.
const WINDOW_RESIZE_BORDER: f64 = 5.0;
/// Side of the square corner grips. A press anywhere inside a corner square
/// resizes both axes at once, even when it is inset from the thin edge strip.
const WINDOW_RESIZE_CORNER: f64 = 16.0;

struct WindowResizeLayer {
    enabled: bool,
}

struct WindowResizeWidget {
    enabled: bool,
    size: frust::kurbo::Size,
}

impl WindowResizeWidget {
    fn edge_at(&self, x: f64, y: f64) -> Option<frust::ResizeEdge> {
        if !self.enabled || self.size.width <= 0.0 || self.size.height <= 0.0 {
            return None;
        }
        use frust::ResizeEdge;
        let b = WINDOW_RESIZE_BORDER;
        let c = WINDOW_RESIZE_CORNER;
        let near_left = x <= c;
        let near_right = x >= self.size.width - c;
        let near_top = y <= c;
        let near_bottom = y >= self.size.height - c;
        // True corner squares take priority over the thin edge strips so
        // pressing anywhere inside the bottom-right (or any) corner drags
        // width and height together.
        if near_left && near_top {
            return Some(ResizeEdge::NorthWest);
        }
        if near_right && near_top {
            return Some(ResizeEdge::NorthEast);
        }
        if near_left && near_bottom {
            return Some(ResizeEdge::SouthWest);
        }
        if near_right && near_bottom {
            return Some(ResizeEdge::SouthEast);
        }
        if x <= b {
            Some(ResizeEdge::West)
        } else if x >= self.size.width - b {
            Some(ResizeEdge::East)
        } else if y <= b {
            Some(ResizeEdge::North)
        } else if y >= self.size.height - b {
            Some(ResizeEdge::South)
        } else {
            None
        }
    }

    fn resize_cursor(edge: frust::ResizeEdge) -> crate::win::ResizeCursor {
        use crate::win::ResizeCursor;
        use frust::ResizeEdge;
        match edge {
            ResizeEdge::NorthWest | ResizeEdge::SouthEast => ResizeCursor::Nwse,
            ResizeEdge::NorthEast | ResizeEdge::SouthWest => ResizeCursor::Nesw,
            ResizeEdge::West | ResizeEdge::East => ResizeCursor::We,
            ResizeEdge::North | ResizeEdge::South => ResizeCursor::Ns,
        }
    }
}

impl<State: 'static> View<State> for WindowResizeLayer {
    type Element = WindowResizeWidget;

    fn build(&self, _ctx: &mut frust::authoring::BuildCtx<'_>) -> WindowResizeWidget {
        WindowResizeWidget {
            enabled: self.enabled,
            size: frust::kurbo::Size::ZERO,
        }
    }

    fn rebuild(
        &self,
        prev: &Self,
        element: &mut WindowResizeWidget,
        _ctx: &mut frust::authoring::BuildCtx<'_>,
    ) -> frust::authoring::ChangeFlags {
        element.enabled = self.enabled;
        if prev.enabled != self.enabled {
            frust::authoring::ChangeFlags::PAINT
        } else {
            frust::authoring::ChangeFlags::NONE
        }
    }
}

impl frust::authoring::Widget for WindowResizeWidget {
    fn layout(
        &mut self,
        _ctx: &mut frust::authoring::LayoutCtx,
        bc: &frust::authoring::BoxConstraints,
    ) -> frust::kurbo::Size {
        self.size = bc.max();
        self.size
    }

    fn paint(
        &mut self,
        _ctx: &mut frust::authoring::PaintCtx,
        _scene: &mut dyn frust::authoring::PaintScene,
    ) {
    }

    fn event(
        &mut self,
        ctx: &mut frust::authoring::EventCtx,
        event: &frust::authoring::InputEvent,
    ) -> frust::authoring::EventResult {
        use frust::authoring::{EventResult, InputEvent, PointerButton, PointerPhase};
        let InputEvent::Pointer(pe) = event else {
            return EventResult::Ignored;
        };
        let edge = self.edge_at(pe.position.x, pe.position.y);
        match pe.phase {
            PointerPhase::Move => {
                match edge {
                    Some(edge) => {
                        crate::win::set_resize_cursor(Self::resize_cursor(edge));
                        #[cfg(not(windows))]
                        {
                            use frust::ResizeEdge;
                            ctx.set_cursor(match edge {
                                ResizeEdge::North | ResizeEdge::South => CursorIcon::RowResize,
                                _ => CursorIcon::ColResize,
                            });
                        }
                        // Keep the move from reaching the editor/scrollbar
                        // underneath, so their hover cursors cannot overwrite
                        // the native resize cursor we just selected.
                        EventResult::Handled
                    }
                    None => {
                        crate::win::set_resize_cursor(crate::win::ResizeCursor::None);
                        EventResult::Ignored
                    }
                }
            }
            PointerPhase::Down if pe.button == PointerButton::Primary && edge.is_some() => {
                push_window_command(WindowCommand::BeginResize(edge.unwrap()));
                EventResult::Handled
            }
            _ => EventResult::Ignored,
        }
    }

    fn semantics(&self, _ctx: &mut frust::authoring::SemanticsCtx) {}

    fn hit_test_self(&self) -> bool {
        true
    }

    fn visit_children(&self, _visitor: &mut dyn FnMut(&frust::authoring::ChildPod)) {}
}

// ---------------------------------------------------------------------------
// Building blocks
// ---------------------------------------------------------------------------

fn inset(left: f64, top: f64, right: f64, bottom: f64) -> EdgeInsets {
    EdgeInsets {
        left,
        top,
        right,
        bottom,
    }
}

fn clear() -> Color {
    Color::from_rgba8(0, 0, 0, 0)
}

/// Menus, ribbon and dialogs use the Light face of Microsoft YaHei (the
/// registered `Microsoft YaHei` family carries the 290 Light and 700 Bold
/// faces, selected by weight).
fn ui_font_family() -> frust::authoring::text::FontFamily {
    frust::authoring::text::FontFamily::stack([
        "Microsoft YaHei",
        "Segoe UI",
    ])
}

/// Shell text factory: every `text(…)` in this module gets the Microsoft
/// YaHei Light family stack.
fn text(content: impl Into<String>) -> frust::TextView {
    frust::text(content).family(ui_font_family())
}

/// Shell text-field factory: opts into the theme's UI font family (Microsoft
/// YaHei Light) while keeping the field's own size/weight.
fn text_input<State: 'static, F: Fn(&mut State, String) + 'static>(
    value: impl Into<String>,
    on_change: F,
) -> frust::TextInputView<State> {
    frust::text_input(value, on_change)
        .themed_family(frust::authoring::ThemeTextType::LabelLarge)
}

fn filler(color: Color) -> AnyView<State> {
    any(colored_box::<State>().fill(color).expand())
}

fn hover_wrap(view: AnyView<State>, key: String) -> AnyView<State> {
    let enter = key.clone();
    let hover = key.clone();
    let exit = key;
    any(
        mouse_region(view)
            .cursor(CursorIcon::Pointer)
            .on_enter(move |s: &mut State| {
                if s.hover.as_deref() != Some(enter.as_str()) {
                    s.hover = Some(enter.clone());
                }
            })
            // Overlay-hosted items (file/lang/paste menus) do not receive a normal
            // top-level hover pass in FrustUI 0.6.8, so a region that was already
            // entered never re-fires `on_enter` when the pointer moves back up over
            // it. Re-assert the hovered key on every move inside the region; the
            // repaint requests the rebuild that paints the new highlight.
            .on_hover(move |s: &mut State, _| {
                if s.hover.as_deref() != Some(hover.as_str()) {
                    s.hover = Some(hover.clone());
                    frust::request_repaint();
                }
            })
            .on_exit(move |s: &mut State| {
                if s.hover.as_deref() == Some(exit.as_str()) {
                    s.hover = None;
                }
            }),
    )
}

fn is_hover(hover: &Option<String>, key: &str) -> bool {
    hover.as_deref() == Some(key)
}

/// 0.47 colours the active style card with a neutral grey outline.
fn style_active_border(pal: &Palette) -> Color {
    pal.style_active_border
}

/// Rough advance width of shell text (Microsoft YaHei Light): enough to size
/// command cells and style chips without asking the text engine first.
fn text_em(s: &str) -> f64 {
    s.chars()
        .map(|c| {
            if (c as u32) >= 0x2E80 {
                1.0
            } else if c == ' ' {
                0.32
            } else {
                0.58
            }
        })
        .sum()
}

/// Compact ribbon icon button (0.47 `.rbtn`). The default variant is the
/// 32 × 32 icon-only cell from the reference screenshot; the right-click menu
/// can turn on command labels (`show_labels`) or switch to compact / two-row
/// density, in which case the cell adapts its footprint and label placement.
#[allow(clippy::too_many_arguments)]
fn icon_btn(
    opts: RibbonOptions,
    icon: StrokedIconSource,
    label: String,
    key: String,
    active: bool,
    enabled: bool,
    hover: &Option<String>,
    pal: &Palette,
    on_press: impl Fn(&mut State) + 'static,
) -> AnyView<State> {
    let p = *pal;
    let hov = is_hover(hover, &key);
    let bg = if active && enabled {
        p.accent_weak
    } else if hov && enabled {
        p.hover
    } else {
        clear()
    };
    let fg = if !enabled {
        p.muted
    } else if active {
        p.accent
    } else {
        p.text
    };

    let body: AnyView<State> = if opts.show_labels && opts.two_row {
        // Two-row layout with labels: a compact horizontal command cell.
        let fs: f32 = 10.0;
        let w = (14.0 + 4.0 + text_em(&label) * fs as f64 + 10.0).max(46.0);
        let inner = row()
            .cross_axis(CrossAxisAlignment::Center)
            .gap(4.0)
            .child(any(
                frust::icon(icon).size(14.0).stroke_width(1.6).color(fg),
            ))
            .child(any(text(label).size(fs).color(fg)));
        any(SizedBox(Some(w), Some(24.0)).child(
            container(Align(Alignment::CENTER, inner))
                .fill(bg)
                .radius(4.0),
        ))
    } else if opts.show_labels {
        // Stacked icon + caption cell.
        let (fs, icon_px, h, min_w): (f32, f64, f64, f64) = if opts.compact {
            (9.5, 14.0, 38.0, 32.0)
        } else {
            (10.5, 17.0, 46.0, 40.0)
        };
        let w = (text_em(&label) * fs as f64 + 12.0).max(min_w);
        let inner = column()
            .cross_axis(CrossAxisAlignment::Center)
            .gap(1.0)
            .child(any(
                frust::icon(icon)
                    .size(icon_px)
                    .stroke_width(1.6)
                    .color(fg),
            ))
            .child(any(text(label).size(fs).color(fg)));
        any(SizedBox(Some(w), Some(h)).child(
            container(Align(Alignment::new(0.0, -0.12), inner))
                .fill(bg)
                .radius(4.0),
        ))
    } else {
        let (cell, icon_px, stroke, center_y) = if opts.compact {
            (26.0, 15.0, 1.5, 0.0)
        } else if opts.two_row {
            (28.0, 16.0, 1.5, 0.0)
        } else {
            (32.0, 20.0, 1.6, -0.42)
        };
        any(SizedBox(Some(cell), Some(cell)).child(
            container(Align(
                Alignment::new(0.0, center_y),
                frust::icon(icon)
                    .size(icon_px)
                    .stroke_width(stroke)
                    .color(fg),
            ))
            .fill(bg)
            .radius(4.0),
        ))
    };
    let btn = GestureDetector(body).on_tap(move |s: &mut State| {
        if enabled {
            on_press(s);
        }
    });
    hover_wrap(any(btn), key)
}

/// Style-gallery card (正文 / 标题 1–6), matching 0.47 `.style-card`.
/// The standard variant is the 44 px card from the reference screenshot; the
/// optional compact/two-row variants shrink it to 30/26 px so the styles group
/// can reflow to two rows when its width is dragged narrower.
#[allow(clippy::too_many_arguments)]
fn style_card(
    _opts: RibbonOptions,
    compact: bool,
    two_row: bool,
    width_override: Option<f64>,
    label: String,
    key: String,
    active: bool,
    level: u8,
    hover: &Option<String>,
    pal: &Palette,
    on_press: impl Fn(&mut State) + 'static,
) -> AnyView<State> {
    let p = *pal;
    let hov = is_hover(hover, &key);
    let bg = if active {
        p.paper
    } else if hov {
        p.hover
    } else {
        clear()
    };
    let fg = p.text;
    let border = if active {
        style_active_border(pal)
    } else {
        clear()
    };
    let em = text_em(&label);
    let dense = compact || two_row || width_override.is_some();
    let (font_size, height, pad_x) : (f32, f64, f64) = if !dense {
        let fs = match level {
            1 => 15.0,
            2 => 14.0,
            3 => 13.5,
            4 => 13.0,
            5 => 12.5,
            6 => 12.0,
            _ => 11.5,
        };
        (fs, 44.0, 15.5)
    } else {
        let base: f32 = if two_row {
            match level {
                1 => 12.8,
                2 => 12.2,
                3 => 11.8,
                4 => 11.4,
                5 => 11.0,
                6 => 10.6,
                _ => 9.8,
            }
        } else {
            match level {
                1 => 13.3,
                2 => 12.7,
                3 => 12.2,
                4 => 11.8,
                5 => 11.4,
                6 => 11.0,
                _ => 10.5,
            }
        };
        let fs = if let Some(w) = width_override {
            let fit = ((w - 7.0) / em.max(0.4)) as f32;
            base.min(fit).max(8.2)
        } else {
            base
        };
        (fs, if two_row { 26.0 } else { 30.0 }, if two_row { 8.0 } else { 10.0 })
    };
    let width = if let Some(w) = width_override {
        w.max(24.0)
    } else if !dense {
        (em * font_size as f64 + pad_x).max(if level == 0 { 54.0 } else { 50.0 })
    } else {
        (em * font_size as f64 + pad_x).max(if level == 0 {
            if two_row { 38.0 } else { 42.0 }
        } else if two_row {
            36.0
        } else {
            40.0
        })
    };
    let weight = if level == 0 {
        FontWeight::LIGHT
    } else {
        FontWeight::SEMI_BOLD
    };
    let body = SizedBox(Some(width), Some(height)).child(
        container(Align(
            Alignment::CENTER,
            text(label).size(font_size).color(fg).weight(weight),
        ))
        .fill(bg)
        .radius(3.0)
        .border(border, if active { if dense { 1.5 } else { 2.0 } } else { 1.0 }),
    );
    let btn = GestureDetector(body).on_tap(on_press);
    hover_wrap(any(btn), key)
}

/// Adaptive single-row / two-row flow used inside a ribbon group. It lays its
/// buttons out in one row at the natural width; when the group is dragged
/// narrower than that (or "两行" is selected) it greedily wraps them into at
/// most two rows that still fit the 63 px ribbon content height. The minimum
/// width required for the two-row form is published to `min_widths` so the
/// group's resize handle cannot shrink past a layout that would clip buttons.
struct AdaptiveRow<State: 'static> {
    children: Vec<AnyView<State>>,
    gap: f64,
    pad_l: f64,
    pad_r: f64,
    top_pad: f64,
    force_two_row: bool,
    center_rows: bool,
    group: String,
    min_widths: Rc<RefCell<HashMap<String, f64>>>,
}

struct AdaptiveRowWidget {
    children: Vec<frust::authoring::ChildPod>,
    gap: f64,
    pad_l: f64,
    pad_r: f64,
    top_pad: f64,
    force_two_row: bool,
    center_rows: bool,
    group: String,
    min_widths: Rc<RefCell<HashMap<String, f64>>>,
}

impl<State: 'static> frust::View<State> for AdaptiveRow<State> {
    type Element = AdaptiveRowWidget;

    fn build(&self, ctx: &mut frust::authoring::BuildCtx<'_>) -> AdaptiveRowWidget {
        AdaptiveRowWidget {
            children: self
                .children
                .iter()
                .map(|v| frust::authoring::build_child(v, ctx))
                .collect(),
            gap: self.gap,
            pad_l: self.pad_l,
            pad_r: self.pad_r,
            top_pad: self.top_pad,
            force_two_row: self.force_two_row,
            center_rows: self.center_rows,
            group: self.group.clone(),
            min_widths: self.min_widths.clone(),
        }
    }

    fn rebuild(
        &self,
        prev: &Self,
        element: &mut AdaptiveRowWidget,
        ctx: &mut frust::authoring::BuildCtx<'_>,
    ) -> frust::authoring::ChangeFlags {
        let mut flags = frust::authoring::ChangeFlags::NONE;
        if (prev.gap - self.gap).abs() > 0.001
            || (prev.pad_l - self.pad_l).abs() > 0.001
            || (prev.pad_r - self.pad_r).abs() > 0.001
            || (prev.top_pad - self.top_pad).abs() > 0.001
            || prev.force_two_row != self.force_two_row
            || prev.center_rows != self.center_rows
        {
            element.gap = self.gap;
            element.pad_l = self.pad_l;
            element.pad_r = self.pad_r;
            element.top_pad = self.top_pad;
            element.force_two_row = self.force_two_row;
            element.center_rows = self.center_rows;
            flags |= frust::authoring::ChangeFlags::LAYOUT;
        }
        if prev.group != self.group {
            element.group = self.group.clone();
        }
        if prev.children.len() != self.children.len() {
            for (v, pod) in prev.children.iter().zip(element.children.iter_mut()) {
                frust::authoring::teardown_child(v, pod, ctx);
            }
            element.children = self
                .children
                .iter()
                .map(|v| frust::authoring::build_child(v, ctx))
                .collect();
            flags |= frust::authoring::ChangeFlags::LAYOUT;
        } else {
            for ((pv, cv), pod) in prev
                .children
                .iter()
                .zip(self.children.iter())
                .zip(element.children.iter_mut())
            {
                flags |= frust::authoring::rebuild_child(pv, cv, pod, ctx);
            }
        }
        flags
    }

    fn teardown(&self, element: &mut AdaptiveRowWidget, ctx: &mut frust::authoring::BuildCtx<'_>) {
        for (v, pod) in self.children.iter().zip(element.children.iter_mut()) {
            frust::authoring::teardown_child(v, pod, ctx);
        }
    }
}

impl frust::authoring::Widget for AdaptiveRowWidget {
    fn layout(
        &mut self,
        ctx: &mut frust::authoring::LayoutCtx,
        bc: &frust::authoring::BoxConstraints,
    ) -> frust::kurbo::Size {
        use frust::kurbo::{Point, Size};
        let n = self.children.len();
        if n == 0 {
            return Size::new(self.pad_l + self.pad_r, 0.0);
        }
        let content_h = RIBBON_CONTENT_HEIGHT;
        let measure_bc = frust::authoring::BoxConstraints::loose(Size::new(
            f64::INFINITY,
            content_h,
        ));
        let sizes: Vec<Size> = self
            .children
            .iter_mut()
            .map(|pod| pod.layout_child(ctx, &measure_bc))
            .collect();
        let gap = self.gap.max(0.0);
        let row_content_w = |range: std::ops::Range<usize>| -> f64 {
            let cnt = range.len();
            if cnt == 0 {
                return 0.0;
            }
            let mut w = 0.0;
            for i in range {
                w += sizes[i].width;
            }
            w + gap * (cnt.saturating_sub(1)) as f64
        };
        let sum_w: f64 = sizes.iter().map(|s| s.width).sum();
        let natural_inner = sum_w + gap * (n.saturating_sub(1)) as f64;
        let natural_w = self.pad_l + natural_inner + self.pad_r;
        let max_child_h = sizes.iter().fold(0.0_f64, |m, s| m.max(s.height));
        // Two wrapped rows must fit inside the 63 px content band; tall custom
        // cells (paste select, zoom readout, about card) stay single-row.
        let wrap_allowed = n > 1 && sizes.iter().all(|s| s.height <= 34.5);
        let avail_w = if bc.max().width.is_finite() {
            bc.max().width
        } else {
            f64::INFINITY
        };
        let force_two = self.force_two_row && wrap_allowed;

        if force_two {
            // Explicit "两行" layout: split the buttons into two balanced
            // rows. Extra group width is shared evenly between the buttons of
            // each row, so a resized group keeps an even rhythm.
            let mut best_k = 1;
            let mut best_w = f64::INFINITY;
            for k in 1..n {
                let w = row_content_w(0..k)
                    .max(row_content_w(k..n))
                    + self.pad_l
                    + self.pad_r;
                if w + 0.01 < best_w {
                    best_w = w;
                    best_k = k;
                }
            }
            if !best_w.is_finite() {
                best_w = natural_w;
            }
            self.min_widths
                .borrow_mut()
                .insert(self.group.clone(), (best_w + 1.0).max(RIBBON_GROUP_MIN_WIDTH));

            let rows: Vec<Vec<usize>> = vec![
                (0..best_k).collect(),
                (best_k..n).collect(),
            ];
            let row_gap = 3.0;
            let row_ws: Vec<f64> = rows
                .iter()
                .map(|r| {
                    r.iter().map(|&i| sizes[i].width).sum::<f64>()
                        + gap * (r.len().saturating_sub(1)) as f64
                })
                .collect();
            let row_hs: Vec<f64> = rows
                .iter()
                .map(|r| r.iter().fold(0.0_f64, |m, &i| m.max(sizes[i].height)))
                .collect();
            let max_row_w = row_ws.iter().fold(0.0_f64, |m, w| m.max(*w));
            let total_h =
                row_hs.iter().sum::<f64>() + row_gap * (rows.len().saturating_sub(1)) as f64;
            let row_ys: Vec<f64> = if total_h <= content_h {
                let mut ys = Vec::with_capacity(rows.len());
                let mut y = ((content_h - total_h) / 2.0).max(0.0);
                for h in &row_hs {
                    ys.push(y);
                    y += h + row_gap;
                }
                ys
            } else {
                // Standard 32 px buttons: two rows total 64 px in a 63 px band;
                // tuck the second row 1 px up under the first (icons stay clear).
                let mut ys = Vec::with_capacity(rows.len());
                for (ri, h) in row_hs.iter().enumerate() {
                    ys.push(if ri == 0 { 0.0 } else { (content_h - h).max(0.0) });
                }
                ys
            };
            let avail_inner = if avail_w.is_finite() {
                (avail_w - self.pad_l - self.pad_r).max(0.0)
            } else {
                f64::INFINITY
            };
            let used_inner = if avail_inner.is_finite() {
                avail_inner.max(max_row_w)
            } else {
                max_row_w
            };
            for (ri, row) in rows.iter().enumerate() {
                let extra = if used_inner + 0.01 > row_ws[ri] {
                    used_inner - row_ws[ri]
                } else {
                    0.0
                };
                let row_gap_x = if row.len() > 1 {
                    gap + extra / (row.len().saturating_sub(1)) as f64
                } else {
                    gap
                };
                let row_span = if row.len() > 1 {
                    row_ws[ri] + extra
                } else {
                    row_ws[ri]
                };
                let mut x = self.pad_l
                    + if self.center_rows {
                        ((used_inner - row_span) / 2.0).max(0.0)
                    } else {
                        0.0
                    };
                let y = row_ys[ri];
                for &i in row {
                    self.children[i].set_origin(Point::new(x, y));
                    x += sizes[i].width + row_gap_x;
                }
            }
            return Size::new(
                self.pad_l + used_inner + self.pad_r,
                content_h,
            );
        }

        // Standard single-row layout. Buttons are spread evenly over the
        // group's available width: extra width enlarges every gap equally,
        // while dragging narrower compresses the gaps down to `min_gap`.
        // The published minimum width lets the resize handle stop once the
        // gaps reach that minimum instead of wrapping into a second row.
        let min_gap = gap.min(1.0);
        let min_inner = sum_w + min_gap * (n.saturating_sub(1)) as f64;
        let min_w = self.pad_l + min_inner + self.pad_r;
        self.min_widths
            .borrow_mut()
            .insert(self.group.clone(), (min_w + 1.0).max(RIBBON_GROUP_MIN_WIDTH));

        let (used_w, eff_gap) = if avail_w.is_finite() {
            let w = avail_w.max(min_w);
            let inner = (w - self.pad_l - self.pad_r).max(min_inner);
            let g = if n > 1 {
                ((inner - sum_w) / (n.saturating_sub(1)) as f64).max(min_gap)
            } else {
                gap
            };
            (
                self.pad_l + sum_w + g * (n.saturating_sub(1)) as f64 + self.pad_r,
                g,
            )
        } else {
            (natural_w, gap)
        };
        let mut x = self.pad_l;
        for (i, pod) in self.children.iter_mut().enumerate() {
            pod.set_origin(Point::new(x, self.top_pad));
            x += sizes[i].width + eff_gap;
        }
        Size::new(used_w, self.top_pad + max_child_h)
    }

    fn paint(
        &mut self,
        ctx: &mut frust::authoring::PaintCtx,
        scene: &mut dyn frust::authoring::PaintScene,
    ) {
        for pod in &mut self.children {
            pod.paint_child(ctx, scene);
        }
    }

    fn event(
        &mut self,
        ctx: &mut frust::authoring::EventCtx,
        event: &frust::authoring::InputEvent,
    ) -> frust::authoring::EventResult {
        frust::authoring::route_event(&mut self.children, ctx, event)
    }

    fn semantics(&self, ctx: &mut frust::authoring::SemanticsCtx) {
        for pod in &self.children {
            pod.semantics_child(ctx);
        }
    }

    fn hit_test_self(&self) -> bool {
        false
    }

    fn visit_children(&self, visitor: &mut dyn FnMut(&frust::authoring::ChildPod)) {
        for pod in &self.children {
            visitor(pod);
        }
    }
}

/// A resizable ribbon group: the content natural width is measured by
/// layout, a stored width overrides it (clamped to the adaptive minimum so at
/// most two rows are needed), content is clipped to the group, and a 6 px
/// handle on the right edge starts a horizontal drag that updates the width
/// live. The separator, hover/drag accent and optional caption are painted by
/// the group itself.
struct RibbonGroup<State: 'static> {
    name: String,
    width: Option<f64>,
    border: Color,
    accent: Color,
    height: f64,
    content_height: f64,
    center_content: bool,
    child: AnyView<State>,
    handle: AnyView<State>,
    caption: Option<AnyView<State>>,
    natural: Rc<RefCell<HashMap<String, f64>>>,
    min_widths: Rc<RefCell<HashMap<String, f64>>>,
}

struct RibbonGroupWidget {
    name: String,
    width: Option<f64>,
    border: Color,
    accent: Color,
    height: f64,
    content_height: f64,
    center_content: bool,
    child: frust::authoring::ChildPod,
    handle: frust::authoring::ChildPod,
    caption: Option<frust::authoring::ChildPod>,
    natural: Rc<RefCell<HashMap<String, f64>>>,
    min_widths: Rc<RefCell<HashMap<String, f64>>>,
    /// True between a pointer Down on the handle and its Up/Cancel, so the
    /// handle keeps receiving moves even after the pointer leaves its 6 px
    /// hit rect (or the group after a live width change).
    grab_captured: bool,
    /// The handle's laid-out x. It is frozen while a drag is in progress so
    /// the GestureDetector's local coordinate space does not move with the
    /// width (which would halve every delta and stall the drag).
    handle_x: f64,
    drag_origin_x: Option<f64>,
}

impl<State: 'static> frust::View<State> for RibbonGroup<State> {
    type Element = RibbonGroupWidget;

    fn build(&self, ctx: &mut frust::authoring::BuildCtx<'_>) -> RibbonGroupWidget {
        RibbonGroupWidget {
            name: self.name.clone(),
            width: self.width,
            border: self.border,
            accent: self.accent,
            height: self.height,
            content_height: self.content_height,
            center_content: self.center_content,
            child: frust::authoring::build_child(&self.child, ctx),
            handle: frust::authoring::build_child(&self.handle, ctx),
            caption: self
                .caption
                .as_ref()
                .map(|v| frust::authoring::build_child(v, ctx)),
            natural: self.natural.clone(),
            min_widths: self.min_widths.clone(),
            grab_captured: false,
            handle_x: 0.0,
            drag_origin_x: None,
        }
    }

    fn rebuild(
        &self,
        prev: &Self,
        element: &mut RibbonGroupWidget,
        ctx: &mut frust::authoring::BuildCtx<'_>,
    ) -> frust::authoring::ChangeFlags {
        let mut flags = frust::authoring::ChangeFlags::NONE;
        if prev.width != self.width {
            element.width = self.width;
            flags |= frust::authoring::ChangeFlags::LAYOUT;
        }
        if prev.border != self.border || prev.accent != self.accent {
            element.border = self.border;
            element.accent = self.accent;
            flags |= frust::authoring::ChangeFlags::PAINT;
        }
        if (prev.height - self.height).abs() > 0.001
            || (prev.content_height - self.content_height).abs() > 0.001
            || prev.center_content != self.center_content
        {
            element.height = self.height;
            element.content_height = self.content_height;
            element.center_content = self.center_content;
            flags |= frust::authoring::ChangeFlags::LAYOUT;
        }
        if prev.name != self.name {
            element.name = self.name.clone();
        }
        flags |= frust::authoring::rebuild_child(&prev.child, &self.child, &mut element.child, ctx);
        flags |=
            frust::authoring::rebuild_child(&prev.handle, &self.handle, &mut element.handle, ctx);
        match (&prev.caption, &self.caption) {
            (Some(pv), Some(cv)) => {
                if let Some(pod) = element.caption.as_mut() {
                    flags |= frust::authoring::rebuild_child(pv, cv, pod, ctx);
                }
            }
            (None, Some(cv)) => {
                element.caption = Some(frust::authoring::build_child(cv, ctx));
                flags |= frust::authoring::ChangeFlags::LAYOUT;
            }
            (Some(pv), None) => {
                if let Some(mut pod) = element.caption.take() {
                    frust::authoring::teardown_child(pv, &mut pod, ctx);
                }
                flags |= frust::authoring::ChangeFlags::LAYOUT;
            }
            (None, None) => {}
        }
        flags
    }

    fn teardown(&self, element: &mut RibbonGroupWidget, ctx: &mut frust::authoring::BuildCtx<'_>) {
        frust::authoring::teardown_child(&self.child, &mut element.child, ctx);
        frust::authoring::teardown_child(&self.handle, &mut element.handle, ctx);
        if let (Some(v), Some(pod)) = (&self.caption, element.caption.as_mut()) {
            frust::authoring::teardown_child(v, pod, ctx);
        }
    }
}

impl frust::authoring::Widget for RibbonGroupWidget {
    fn layout(
        &mut self,
        ctx: &mut frust::authoring::LayoutCtx,
        bc: &frust::authoring::BoxConstraints,
    ) -> frust::kurbo::Size {
        use frust::kurbo::{Point, Size};
        let content_h = self.content_height;
        let measure_bc = frust::authoring::BoxConstraints::loose(Size::new(
            f64::INFINITY,
            content_h,
        ));
        let natural_size = self.child.layout_child(ctx, &measure_bc);
        let natural = (natural_size.width + 1.0).max(RIBBON_GROUP_MIN_WIDTH);
        self.natural.borrow_mut().insert(self.name.clone(), natural);
        let min_w = self
            .min_widths
            .borrow()
            .get(&self.name)
            .copied()
            .unwrap_or(RIBBON_GROUP_MIN_WIDTH)
            .max(RIBBON_GROUP_MIN_WIDTH);
        let width = self
            .width
            .unwrap_or(natural)
            .max(min_w)
            .max(RIBBON_GROUP_MIN_WIDTH);
        let clip_w = (width - 1.0).max(0.0);
        // Re-lay the content under the final width so the adaptive flow can
        // wrap buttons into two rows when the group was dragged narrower.
        let fit_bc = frust::authoring::BoxConstraints::loose(Size::new(clip_w, content_h));
        let child_size = self.child.layout_child(ctx, &fit_bc);
        let height = self.height;
        // 0.47 compact ribbon: buttons sit 5 px below the ribbon content top;
        // full-height children (paste-mode cell, wrapped rows) start at 0.
        let y = if child_size.height >= content_h - 0.5 {
            0.0
        } else {
            5.0
        };
        let cx = if self.center_content && child_size.width + 0.5 < clip_w {
            ((clip_w - child_size.width) / 2.0).max(0.0)
        } else {
            0.0
        };
        self.child.set_origin(Point::new(cx, y));
        if let Some(cap) = self.caption.as_mut() {
            let cap_bc = frust::authoring::BoxConstraints::tight(Size::new(clip_w, RIBBON_CAPTION_HEIGHT));
            let _ = cap.layout_child(ctx, &cap_bc);
            // Optical lift: the caption sits half a character higher than the
            // raw content-box baseline so it reads closer to the controls.
            cap.set_origin(Point::new(0.0, content_h - 5.0));
        }
        let handle_bc = frust::authoring::BoxConstraints::tight(Size::new(6.0, height));
        let _ = self.handle.layout_child(ctx, &handle_bc);
        let target_x = width - 6.0;
        if let Some(frozen) = self.drag_origin_x {
            self.handle
                .set_origin(Point::new(frozen, 0.0));
        } else {
            self.handle_x = target_x;
            self.handle.set_origin(Point::new(target_x, 0.0));
        }
        bc.constrain(Size::new(width, height))
    }

    fn paint(
        &mut self,
        ctx: &mut frust::authoring::PaintCtx,
        scene: &mut dyn frust::authoring::PaintScene,
    ) {
        let origin = ctx.origin();
        let size = ctx.size();
        let clip_w = (size.width - 1.0).max(0.0);
        scene.push_clip(origin, frust::kurbo::Size::new(clip_w, size.height));
        self.child.paint_child(ctx, scene);
        scene.pop_clip();
        if let Some(cap) = self.caption.as_mut() {
            cap.paint_child(ctx, scene);
        }
        scene.fill_rect(
            frust::kurbo::Point::new(origin.x + size.width - 1.0, origin.y + 3.0),
            frust::kurbo::Size::new(1.0, size.height - 3.0),
            self.border,
        );
        // Hover/drag accent bar sits exactly on the separator line (the last
        // two pixels before the right edge) rather than a few pixels left.
        scene.fill_rect(
            frust::kurbo::Point::new(origin.x + size.width - 2.0, origin.y + 3.0),
            frust::kurbo::Size::new(2.0, size.height - 3.0),
            self.accent,
        );
        self.handle.paint_child(ctx, scene);
    }

    fn event(
        &mut self,
        ctx: &mut frust::authoring::EventCtx,
        event: &frust::authoring::InputEvent,
    ) -> frust::authoring::EventResult {
        use frust::authoring::{InputEvent, PointerPhase};
        if let InputEvent::Pointer(pe) = event {
            if pe.phase == PointerPhase::Down && self.handle.contains(pe.position) {
                self.grab_captured = true;
                self.drag_origin_x = Some(self.handle_x);
            }
            if self.grab_captured {
                let res = self.handle.event_child(ctx, event);
                if matches!(pe.phase, PointerPhase::Up | PointerPhase::Cancel) {
                    self.grab_captured = false;
                    self.drag_origin_x = None;
                    // Put the hit-test handle back on the (new) right edge.
                    ctx.request_layout();
                }
                return res;
            }
        }
        let handle = frust::authoring::route_event_single(&mut self.handle, ctx, event);
        if !matches!(handle, frust::authoring::EventResult::Ignored) {
            return handle;
        }
        frust::authoring::route_event_single(&mut self.child, ctx, event)
    }

    fn semantics(&self, ctx: &mut frust::authoring::SemanticsCtx) {
        self.child.semantics_child(ctx);
        self.handle.semantics_child(ctx);
        if let Some(cap) = &self.caption {
            cap.semantics_child(ctx);
        }
    }

    fn hit_test_self(&self) -> bool {
        false
    }

    fn visit_children(&self, visitor: &mut dyn FnMut(&frust::authoring::ChildPod)) {
        visitor(&self.child);
        visitor(&self.handle);
        if let Some(cap) = &self.caption {
            visitor(cap);
        }
    }
}

/// Horizontal scroller for the whole ribbon strip: the child is laid out
/// with unbounded width, clipped to the viewport, shifted by the stored
/// offset, and wheel scrolling moves it left/right (with a 3 px scrollbar).
struct RibbonScroll<State: 'static> {
    child: AnyView<State>,
    track: Color,
    thumb: Color,
    /// Changing this (the active ribbon tab) resets the horizontal offset.
    reset_key: u8,
}

struct RibbonScrollWidget {
    child: frust::authoring::ChildPod,
    track: Color,
    thumb: Color,
    reset_key: u8,
    offset: f64,
    max_offset: f64,
    viewport_w: f64,
    height: f64,
    /// Pointer-down grab offset inside the thumb while dragging it.
    drag_grab: Option<f64>,
}

impl RibbonScrollWidget {
    fn sync_child(&mut self) {
        self.child.set_origin(frust::kurbo::Point::new(-self.offset, 0.0));
    }

    /// `(thumb_width, thumb_left)` in local ribbon coordinates.
    fn thumb_metrics(&self) -> (f64, f64) {
        let track_w = self.viewport_w.max(1.0);
        let thumb_w = (track_w * track_w / (track_w + self.max_offset))
            .clamp(24.0_f64.min(track_w), track_w);
        let t = if self.max_offset > 0.0 {
            (self.offset / self.max_offset).clamp(0.0, 1.0)
        } else {
            0.0
        };
        (thumb_w, t * (track_w - thumb_w).max(0.0))
    }
}

impl<State: 'static> frust::View<State> for RibbonScroll<State> {
    type Element = RibbonScrollWidget;

    fn build(&self, ctx: &mut frust::authoring::BuildCtx<'_>) -> RibbonScrollWidget {
        RibbonScrollWidget {
            child: frust::authoring::build_child(&self.child, ctx),
            track: self.track,
            thumb: self.thumb,
            reset_key: self.reset_key,
            offset: 0.0,
            max_offset: 0.0,
            viewport_w: 0.0,
            height: 0.0,
            drag_grab: None,
        }
    }

    fn rebuild(
        &self,
        prev: &Self,
        element: &mut RibbonScrollWidget,
        ctx: &mut frust::authoring::BuildCtx<'_>,
    ) -> frust::authoring::ChangeFlags {
        let mut flags = frust::authoring::ChangeFlags::NONE;
        if prev.track != self.track || prev.thumb != self.thumb {
            element.track = self.track;
            element.thumb = self.thumb;
            flags |= frust::authoring::ChangeFlags::PAINT;
        }
        if prev.reset_key != self.reset_key {
            element.reset_key = self.reset_key;
            element.offset = 0.0;
            flags |= frust::authoring::ChangeFlags::LAYOUT;
        }
        flags
            | frust::authoring::rebuild_child(&prev.child, &self.child, &mut element.child, ctx)
    }

    fn teardown(&self, element: &mut RibbonScrollWidget, ctx: &mut frust::authoring::BuildCtx<'_>) {
        frust::authoring::teardown_child(&self.child, &mut element.child, ctx);
    }
}

impl frust::authoring::Widget for RibbonScrollWidget {
    fn layout(
        &mut self,
        ctx: &mut frust::authoring::LayoutCtx,
        bc: &frust::authoring::BoxConstraints,
    ) -> frust::kurbo::Size {
        let child_bc = frust::authoring::BoxConstraints::new(
            frust::kurbo::Size::new(0.0, 0.0),
            frust::kurbo::Size::new(f64::INFINITY, 150.0),
        );
        let child_size = self.child.layout_child(ctx, &child_bc);
        let viewport_w = if bc.max().width.is_finite() {
            bc.max().width
        } else {
            child_size.width
        };
        let height = child_size.height;
        let final_size = bc.constrain(frust::kurbo::Size::new(viewport_w, height));
        self.viewport_w = viewport_w;
        // The strip's parent (the fixed-height ribbon Stack slot) may clamp
        // the height below the child row's stretched height; the track is
        // painted at the clamped bottom, so hit testing must use that height.
        self.height = final_size.height;
        self.max_offset = (child_size.width - viewport_w).max(0.0);
        self.offset = self.offset.clamp(0.0, self.max_offset);
        self.sync_child();
        final_size
    }

    fn paint(
        &mut self,
        ctx: &mut frust::authoring::PaintCtx,
        scene: &mut dyn frust::authoring::PaintScene,
    ) {
        let origin = ctx.origin();
        let size = ctx.size();
        scene.push_clip(origin, size);
        self.child.paint_child(ctx, scene);
        scene.pop_clip();
        if self.max_offset > 0.5 && size.width > 8.0 {
            let track_y = origin.y + size.height - 3.0;
            scene.fill_rounded_rect(
                frust::kurbo::Point::new(origin.x, track_y),
                frust::kurbo::Size::new(size.width, 3.0),
                1.5,
                self.track,
            );
            let thumb_w =
                (size.width * size.width / (size.width + self.max_offset)).clamp(24.0, size.width);
            let t = (self.offset / self.max_offset).clamp(0.0, 1.0);
            let thumb_x = origin.x + t * (size.width - thumb_w);
            scene.fill_rounded_rect(
                frust::kurbo::Point::new(thumb_x, track_y),
                frust::kurbo::Size::new(thumb_w, 3.0),
                1.5,
                self.thumb,
            );
        }
    }

    fn event(
        &mut self,
        ctx: &mut frust::authoring::EventCtx,
        event: &frust::authoring::InputEvent,
    ) -> frust::authoring::EventResult {
        if let frust::authoring::InputEvent::Scroll { delta, .. } = event {
            use frust::authoring::ScrollDelta;
            let amount = match delta {
                ScrollDelta::Lines(x, y) => {
                    if x.abs() > 0.0 {
                        x * 36.0
                    } else {
                        -y * 36.0
                    }
                }
                ScrollDelta::Pixels(x, y) => {
                    if x.abs() > 0.0 {
                        *x
                    } else {
                        -y
                    }
                }
            };
            if self.max_offset > 0.0 && amount.is_finite() && amount != 0.0 {
                let next = (self.offset + amount).clamp(0.0, self.max_offset);
                if (next - self.offset).abs() > 0.001 {
                    self.offset = next;
                    self.sync_child();
                    ctx.request_redraw();
                }
                return frust::authoring::EventResult::Handled;
            }
            return frust::authoring::EventResult::Ignored;
        }
        if let frust::authoring::InputEvent::Pointer(pe) = event {
            use frust::authoring::{PointerButton, PointerPhase};
            // An active thumb drag owns the pointer until release/cancel.
            if let Some(grab) = self.drag_grab {
                match pe.phase {
                    PointerPhase::Move => {
                        let (thumb_w, _) = self.thumb_metrics();
                        let span = (self.viewport_w - thumb_w).max(1.0);
                        let left = (pe.position.x - grab).clamp(0.0, span);
                        let next = (left / span * self.max_offset).clamp(0.0, self.max_offset);
                        if (next - self.offset).abs() > 0.001 {
                            self.offset = next;
                            self.sync_child();
                            ctx.request_redraw();
                        }
                        ctx.set_cursor(CursorIcon::Grabbing);
                        return frust::authoring::EventResult::Handled;
                    }
                    PointerPhase::Up | PointerPhase::Cancel => {
                        self.drag_grab = None;
                        return frust::authoring::EventResult::Handled;
                    }
                    _ => return frust::authoring::EventResult::Handled,
                }
            }
            // Generous 8 px hit band around the 3 px visual track at the very
            // bottom of the ribbon.
            let in_track_band = self.max_offset > 0.5
                && self.height > 0.0
                && pe.position.y >= self.height - 8.0
                && pe.position.y <= self.height + 2.0
                && pe.position.x >= 0.0
                && pe.position.x <= self.viewport_w;
            if in_track_band {
                match pe.phase {
                    PointerPhase::Down if pe.button == PointerButton::Primary => {
                        let (thumb_w, thumb_x) = self.thumb_metrics();
                        let on_thumb =
                            pe.position.x >= thumb_x && pe.position.x <= thumb_x + thumb_w;
                        let grab = if on_thumb {
                            pe.position.x - thumb_x
                        } else {
                            // Track click: centre the thumb on the click and
                            // continue as a drag.
                            let span = (self.viewport_w - thumb_w).max(1.0);
                            let left = (pe.position.x - thumb_w * 0.5).clamp(0.0, span);
                            let next = (left / span * self.max_offset).clamp(0.0, self.max_offset);
                            self.offset = next;
                            self.sync_child();
                            ctx.request_redraw();
                            thumb_w * 0.5
                        };
                        self.drag_grab = Some(grab);
                        ctx.capture_pointer();
                        ctx.set_cursor(CursorIcon::Grabbing);
                        return frust::authoring::EventResult::Handled;
                    }
                    PointerPhase::Move => {
                        ctx.set_cursor(CursorIcon::Grab);
                        return frust::authoring::EventResult::Handled;
                    }
                    PointerPhase::Down => return frust::authoring::EventResult::Ignored,
                    _ => {}
                }
            }
        }
        frust::authoring::route_event_single(&mut self.child, ctx, event)
    }

    fn semantics(&self, ctx: &mut frust::authoring::SemanticsCtx) {
        self.child.semantics_child(ctx);
    }

    fn hit_test_self(&self) -> bool {
        true
    }

    frust::authoring::visit_children!(child);
}

/// Compact ribbon group (0.47 `.rgroup`): white background, a 1 px right
/// separator inset 3 px from the top, and buttons aligned 5 px below the top.
/// The right edge carries a 6 px drag handle that resizes the group live and
/// persists its width.
fn group(
    state: &State,
    title: &'static str,
    pal: &Palette,
    buttons: Vec<AnyView<State>>,
) -> AnyView<State> {
    let p = *pal;
    let opts = state.ribbon_options;
    let style_narrow = title == "样式"
        && state
            .ribbon_group_widths
            .get(title)
            .is_some_and(|w| *w < 440.0);
    let dense = opts.compact || opts.two_row;
    let (pad_l, pad_r, gap, top_pad): (f64, f64, f64, f64) = if dense || style_narrow {
        match title {
            "剪贴板" => (8.0, 4.0, 0.0, 0.0),
            "编辑" => (6.0, 6.0, 2.0, 0.0),
            "查找" => (5.0, 5.0, 1.0, 0.0),
            "字体" => (4.0, 4.0, 1.0, 0.0),
            "段落" => (4.0, 4.0, 1.0, 0.0),
            "样式" => (8.0, 8.0, if opts.two_row { 3.0 } else { 4.0 }, 0.0),
            _ => (4.0, 4.0, 1.0, 0.0),
        }
    } else {
        match title {
            "剪贴板" => (15.0, 7.0, 0.0, 0.0),
            "编辑" => (9.0, 9.0, 6.0, 0.0),
            "查找" => (8.0, 8.0, 1.0, 0.0),
            "字体" => (6.0, 6.0, 1.0, 0.0),
            "段落" => (7.5, 7.5, 2.0, 0.0),
            "样式" => (9.0, 22.0, 6.0, 6.0),
            _ => (7.0, 7.0, 2.0, 0.0),
        }
    };
    let content = any(AdaptiveRow {
        children: buttons,
        gap,
        pad_l,
        pad_r,
        top_pad,
        force_two_row: opts.two_row,
        center_rows: opts.center,
        group: title.to_string(),
        min_widths: state.ribbon_group_min.clone(),
    });
    let content_height = RIBBON_CONTENT_HEIGHT;
    let total_height = content_height
        + if opts.show_group_labels {
            RIBBON_CAPTION_HEIGHT
        } else {
            0.0
        };
    let caption = if opts.show_group_labels {
        Some(any(Align(
            Alignment::CENTER,
            text(t(state.lang, title).to_string()).size(10.0).color(p.muted),
        )))
    } else {
        None
    };

    // Right-edge 6 px drag handle. Hover highlights the accent line; the
    // GestureDetector captures the pointer for the whole horizontal drag.
    let key = format!("ribbon-resize:{title}");
    let hovered = is_hover(&state.hover, &key);
    let active = state
        .ribbon_resize
        .as_ref()
        .is_some_and(|r| r.group == title);
    let accent = if active || hovered { p.accent } else { clear() };
    // Transparent hit area: the visible accent bar is painted by
    // RibbonGroupWidget directly on the separator line.
    let bar = SizedBox(Some(6.0), Some(total_height)).child(
        colored_box::<State>().fill(clear()).expand(),
    );
    let name = title.to_string();
    let natural = state.ribbon_group_natural.clone();
    let natural_for_drag = natural.clone();
    let min_for_drag = state.ribbon_group_min.clone();
    let gesture = GestureDetector(bar)
        .drag_start_behavior(DragStartBehavior::Down)
        .on_horizontal_drag_start(move |s: &mut State, _d| {
            let min_w = min_for_drag
                .borrow()
                .get(&name)
                .copied()
                .unwrap_or(RIBBON_GROUP_MIN_WIDTH)
                .max(RIBBON_GROUP_MIN_WIDTH);
            let base = s
                .ribbon_group_widths
                .get(&name)
                .copied()
                .or_else(|| natural_for_drag.borrow().get(&name).copied())
                .unwrap_or(160.0)
                .max(min_w);
            s.ribbon_resize = Some(RibbonResize {
                group: name.clone(),
                width: base,
            });
            s.ribbon_group_widths.insert(name.clone(), base);
        })
        .on_horizontal_drag_update(|s: &mut State, d: frust::DragUpdateDetails| {
            let dx = d.delta.x;
            let group_name = s.ribbon_resize.as_ref().map(|r| r.group.clone());
            let min_w = group_name
                .as_ref()
                .and_then(|n| s.ribbon_group_min.borrow().get(n).copied())
                .unwrap_or(RIBBON_GROUP_MIN_WIDTH)
                .max(RIBBON_GROUP_MIN_WIDTH);
            let next = if let Some(r) = s.ribbon_resize.as_mut() {
                r.width = (r.width + dx).max(min_w);
                Some((r.group.clone(), r.width))
            } else {
                None
            };
            if let Some((name, w)) = next {
                s.ribbon_group_widths.insert(name, w);
            }
        })
        .on_horizontal_drag_end(|s: &mut State, _d| s.finish_ribbon_resize())
        .on_horizontal_drag_cancel(|s: &mut State| s.finish_ribbon_resize());
    let enter_key = key.clone();
    let exit_key = key;
    let region = mouse_region(gesture)
        .cursor(CursorIcon::ColResize)
        .on_enter(move |s: &mut State| {
            if s.hover.as_deref() != Some(enter_key.as_str()) {
                s.hover = Some(enter_key.clone());
            }
        })
        .on_exit(move |s: &mut State| {
            if s.hover.as_deref() == Some(exit_key.as_str()) {
                s.hover = None;
            }
        });
    let width = state.ribbon_group_widths.get(title).copied();
    any(RibbonGroup {
        name: title.to_string(),
        width,
        border: p.border,
        accent,
        height: total_height,
        content_height,
        center_content: opts.center,
        child: content,
        handle: any(region),
        caption,
        natural,
        min_widths: state.ribbon_group_min.clone(),
    })
}

/// Small hoverable square button (title-bar quick actions, tab close …).
fn mini_btn(
    icon: StrokedIconSource,
    label: &str,
    key: String,
    size: f64,
    icon_px: f64,
    hover: &Option<String>,
    pal: &Palette,
    on_press: impl Fn(&mut State) + 'static,
) -> AnyView<State> {
    let p = *pal;
    let hov = is_hover(hover, &key);
    let bg = if hov { p.hover_strong } else { clear() };
    let fg = if hov { p.text } else { p.muted };
    let _ = label;
    let body = SizedBox(Some(size), Some(size)).child(
        container(Align(
            Alignment::CENTER,
            frust::icon(icon).size(icon_px).stroke_width(2.0).color(fg),
        ))
        .fill(bg)
        .radius(4.0),
    );
    let btn = GestureDetector(body).on_tap(on_press);
    hover_wrap(any(btn), key)
}

fn menu_item(
    label: String,
    shortcut: String,
    key: String,
    enabled: bool,
    hover: &Option<String>,
    pal: &Palette,
    on_press: impl Fn(&mut State) + 'static,
) -> AnyView<State> {
    let p = *pal;
    let hov = is_hover(hover, &key);
    let bg = if hov { p.hover } else { p.panel };
    let fg = if enabled { p.text } else { p.muted };
    let content = row()
        .cross_axis(CrossAxisAlignment::Center)
        .child(any(text(label).size(12.5).color(fg)))
        .flex(1, filler(clear()))
        .child(any(text(shortcut).size(11.0).color(p.muted)));
    let view = SizedBox(Some(230.0), Some(30.0)).child(
        GestureDetector(
            container(Padding(inset(10.0, 0.0, 10.0, 0.0), Align(Alignment::new(-1.0, 0.0), content)))
                .fill(bg),
        )
        .on_tap(move |s: &mut State| {
            if enabled {
                s.popup = Popup::None;
                on_press(s);
            }
        }),
    );
    hover_wrap(any(view), key)
}

fn menu_panel(items: Vec<AnyView<State>>, pal: &Palette, width: f64) -> AnyView<State> {
    any(SizedBox(Some(width), None).child(
        container(Padding(inset(4.0, 4.0, 4.0, 4.0), column().children(items)))
            .fill(pal.panel)
            .radius(6.0)
            .border(pal.border, 1.0),
    ))
}

/// Paste-mode menu row: label on top, the 0.47 hint line below, check when
/// selected.
fn paste_menu_item(
    label: String,
    desc: String,
    key: String,
    active: bool,
    hover: &Option<String>,
    pal: &Palette,
    on_press: impl Fn(&mut State) + 'static,
) -> AnyView<State> {
    let p = *pal;
    let hov = is_hover(hover, &key);
    let bg = if hov { p.hover } else { p.panel };
    let mut content = row()
        .cross_axis(CrossAxisAlignment::Center)
        .gap(8.0)
        .child(any(
            column()
                .cross_axis(CrossAxisAlignment::Start)
                .gap(1.0)
                .child(any(text(label).size(12.5).color(p.text)))
                .child(any(text(desc).size(10.5).color(p.muted))),
        ))
        .flex(1, filler(clear()));
    if active {
        content = content.child(any(frust::icon(icons::CHECK).size(13.0).stroke_width(2.0).color(p.accent)));
    }
    let view = SizedBox(Some(236.0), Some(42.0)).child(
        GestureDetector(
            container(Padding(inset(10.0, 0.0, 10.0, 0.0), Align(Alignment::new(-1.0, 0.0), content)))
                .fill(bg)
                .radius(4.0),
        )
        .on_tap(move |s: &mut State| {
            s.popup = Popup::None;
            on_press(s);
        }),
    );
    hover_wrap(any(view), key)
}

// ---------------------------------------------------------------------------
// Title bar (38 px): badge, quick buttons, document tabs, appearance, window
// ---------------------------------------------------------------------------

fn title_bar(state: &State, pal: &Palette) -> AnyView<State> {
    let hover = &state.hover;
    let pal_c = *pal;

    let badge: AnyView<State> = match &state.app_icon {
        Some(src) => any(
            SizedBox(Some(30.0), Some(30.0))
                .child(frust::Image(src.clone()).label("Doc Lite")),
        ),
        None => any(SizedBox(Some(30.0), Some(30.0)).child(
            container(Align(
                Alignment::CENTER,
                text("文".to_string())
                    .size(15.0)
                    .color(Color::WHITE)
                    .weight(FontWeight::BOLD),
            ))
            .fill(pal.accent)
            .radius(6.0),
        )),
    };
    let badge = Padding(inset(0.0, 0.0, 5.0, 0.0), badge);

    let left = Padding(
        inset(10.0, 2.0, 4.0, 0.0),
        row()
            .cross_axis(CrossAxisAlignment::Center)
            .gap(2.0)
            .child(any(badge))
            .child(mini_btn(
                icons::FOLDER_OPEN,
                "打开",
                "q-open".into(),
                28.0,
                18.0,
                hover,
                pal,
                |s| s.open_files(),
            ))
            .child(mini_btn(
                icons::SAVE,
                "保存",
                "q-save".into(),
                28.0,
                18.0,
                hover,
                pal,
                |s| {
                    s.save();
                },
            ))
            .child(any(Padding(
                inset(4.0, 0.0, 4.0, 0.0),
                SizedBox(Some(1.0), Some(18.0)).child(colored_box::<State>().fill(pal.border).expand()),
            )))
            .child(mini_btn(
                icons::UNDO,
                "撤销",
                "q-undo".into(),
                28.0,
                18.0,
                hover,
                pal,
                |s| {
                    run_cmd(s, Command::Undo);
                },
            ))
            .child(mini_btn(
                icons::REDO,
                "重做",
                "q-redo".into(),
                28.0,
                18.0,
                hover,
                pal,
                |s| {
                    run_cmd(s, Command::Redo);
                },
            )),
    );

    let appearance_icon = match state.appearance {
        Appearance::Light => icons::SUN,
        Appearance::Dark => icons::MOON,
        Appearance::Eye => icons::EYE_CARE,
        Appearance::System => icons::MONITOR,
    };
    let right = row()
        .cross_axis(CrossAxisAlignment::Stretch)
        .child(mini_btn(
            appearance_icon,
            "外观",
            "q-appearance".into(),
            28.0,
            18.0,
            hover,
            pal,
            |s| s.cycle_appearance(),
        ))
        .child(win_button(icons::MINUS, 46.0, 14.0, pal, || WindowCommand::Minimize))
        .child(win_button(icons::SQUARE, 46.0, 12.0, pal, || {
            WindowCommand::ToggleMaximized
        }))
        .child(close_button(pal, hover));

    let drag = window_drag_region(
        row()
            .cross_axis(CrossAxisAlignment::Stretch)
            .child(any(left))
            .flex(1, any(Padding(inset(2.0, 5.0, 2.0, 0.0), doc_tabs(state, &pal_c))))
            .child(any(Align(Alignment::new(1.0, 0.0), right))),
    )
    .double_click_toggles_maximize(true);

    any(
        column()
            .cross_axis(CrossAxisAlignment::Stretch)
            .child(any(SizedBox(None, Some(36.0)).child(container(drag).fill(pal_c.panel)))) 
            .child(any(SizedBox(None, Some(1.0)).child(
                colored_box::<State>().fill(pal.border).expand(),
            ))),
    )
}

fn win_button(
    icon: StrokedIconSource,
    width: f64,
    icon_px: f64,
    pal: &Palette,
    command: fn() -> WindowCommand,
) -> AnyView<State> {
    let p = *pal;
    let bg = p.panel;
    let view = SizedBox(Some(width), Some(36.0)).child(
        container(
            GestureDetector(Align(
                Alignment::CENTER,
                frust::icon(icon).size(icon_px).stroke_width(2.0).color(p.text),
            ))
            .on_tap(move |_: &mut State| push_window_command(command())),
        )
        .fill(bg),
    );
    any(view)
}

fn close_button(pal: &Palette, hover: &Option<String>) -> AnyView<State> {
    let p = *pal;
    let closing = is_hover(hover, "win-close");
    let bg = if closing { p.close_hover } else { p.panel };
    let fg = if closing { Color::WHITE } else { p.text };
    let view = SizedBox(Some(46.0), Some(36.0)).child(
        container(
            GestureDetector(Align(
                Alignment::CENTER,
                frust::icon(icons::X).size(15.0).stroke_width(2.0).color(fg),
            ))
            .on_tap(|_: &mut State| push_window_command(WindowCommand::RequestClose)),
        )
        .fill(bg),
    );
    hover_wrap(any(view), "win-close".into())
}

enum TabStripAction {
    Click { index: usize, ctrl: bool },
    Context { index: usize },
    Close(usize),
    Reorder { from: usize, to: usize },
}

struct TabStripPress {
    index: usize,
    start_x: f64,
    on_close: bool,
    dragging: bool,
}

/// Horizontal document-tab strip: lays out the tab visuals followed by the
/// `＋`/`▾` actions, shifts the tab border down 1 px, and handles plain click,
/// Ctrl-click multi-select, close click and live drag-to-reorder.
struct DocTabStrip<State: 'static> {
    tabs: Vec<AnyView<State>>,
    actions: AnyView<State>,
    on_action: frust::authoring::TypedArgCallback<State, TabStripAction>,
    menu_open: bool,
}

struct DocTabStripWidget {
    tabs: Vec<frust::authoring::ChildPod>,
    actions: frust::authoring::ChildPod,
    on_action: frust::authoring::ErasedArgCallback<TabStripAction>,
    tab_rects: Vec<frust::kurbo::Rect>,
    close_rects: Vec<frust::kurbo::Rect>,
    actions_rect: frust::kurbo::Rect,
    press: Option<TabStripPress>,
    drag_index: Option<usize>,
    /// A tab's context menu is open: follow-up pointer events captured by
    /// the menu (e.g. the release that completes an item tap) arrive as plain
    /// pointer events and must reach the owning tab's overlay portal.
    menu_open: bool,
}

impl DocTabStripWidget {
    fn tab_at(&self, pos: frust::kurbo::Point) -> Option<usize> {
        self.tab_rects.iter().position(|r| {
            pos.x >= r.x0 && pos.x <= r.x1 && pos.y >= r.y0 && pos.y <= r.y1
        })
    }

    fn drop_index(&self, x: f64) -> usize {
        for (i, r) in self.tab_rects.iter().enumerate() {
            if x < r.x1 {
                return i;
            }
        }
        self.tab_rects.len().saturating_sub(1)
    }
}

impl<State: 'static> frust::View<State> for DocTabStrip<State> {
    type Element = DocTabStripWidget;

    fn build(&self, ctx: &mut frust::authoring::BuildCtx<'_>) -> DocTabStripWidget {
        DocTabStripWidget {
            tabs: self
                .tabs
                .iter()
                .map(|v| frust::authoring::build_child(v, ctx))
                .collect(),
            actions: frust::authoring::build_child(&self.actions, ctx),
            on_action: frust::authoring::erase_callback_arg(&self.on_action),
            tab_rects: Vec::new(),
            close_rects: Vec::new(),
            actions_rect: frust::kurbo::Rect::ZERO,
            press: None,
            drag_index: None,
            menu_open: self.menu_open,
        }
    }

    fn rebuild(
        &self,
        prev: &Self,
        element: &mut DocTabStripWidget,
        ctx: &mut frust::authoring::BuildCtx<'_>,
    ) -> frust::authoring::ChangeFlags {
        let mut flags = frust::authoring::ChangeFlags::NONE;
        let common = prev.tabs.len().min(self.tabs.len());
        for i in 0..common {
            flags |= frust::authoring::rebuild_child(
                &prev.tabs[i],
                &self.tabs[i],
                &mut element.tabs[i],
                ctx,
            );
        }
        if self.tabs.len() > prev.tabs.len() {
            for v in &self.tabs[prev.tabs.len()..] {
                element.tabs.push(frust::authoring::build_child(v, ctx));
            }
            flags |= frust::authoring::ChangeFlags::LAYOUT | frust::authoring::ChangeFlags::PAINT;
        } else if self.tabs.len() < prev.tabs.len() {
            for i in (self.tabs.len()..prev.tabs.len()).rev() {
                let mut pod = element.tabs.pop().unwrap();
                frust::authoring::teardown_child(&prev.tabs[i], &mut pod, ctx);
            }
            flags |= frust::authoring::ChangeFlags::LAYOUT | frust::authoring::ChangeFlags::PAINT;
        }
        element.on_action = frust::authoring::erase_callback_arg(&self.on_action);
        element.menu_open = self.menu_open;
        flags
            | frust::authoring::rebuild_child(&prev.actions, &self.actions, &mut element.actions, ctx)
    }

    fn teardown(&self, element: &mut DocTabStripWidget, ctx: &mut frust::authoring::BuildCtx<'_>) {
        for (v, pod) in self.tabs.iter().zip(element.tabs.iter_mut()) {
            frust::authoring::teardown_child(v, pod, ctx);
        }
        frust::authoring::teardown_child(&self.actions, &mut element.actions, ctx);
    }
}

impl frust::authoring::Widget for DocTabStripWidget {
    fn layout(
        &mut self,
        ctx: &mut frust::authoring::LayoutCtx,
        bc: &frust::authoring::BoxConstraints,
    ) -> frust::kurbo::Size {
        use frust::kurbo::{Point, Rect, Size};
        const TAB_H: f64 = 31.0;
        const TAB_GAP: f64 = 2.0;
        // Move the tab frame down 1 px (border shifts down, still 31 px tall).
        const TAB_TOP: f64 = 1.0;
        let child_bc = frust::authoring::BoxConstraints::loose(Size::new(f64::INFINITY, TAB_H));
        self.tab_rects.clear();
        self.close_rects.clear();
        let mut x = 0.0;
        for pod in self.tabs.iter_mut() {
            let size = pod.layout_child(ctx, &child_bc);
            let w = size.width;
            let rect = Rect::new(x, TAB_TOP, x + w, TAB_TOP + TAB_H);
            pod.set_origin(Point::new(x, TAB_TOP));
            self.tab_rects.push(rect);
            // Close control: 16×16, 8 px from the right edge, vertically at
            // the same offset as the row content (tab top + 17 px centre).
            let close_right = rect.x1 - 8.0;
            let close_top = rect.y0 + 9.0;
            self.close_rects.push(Rect::new(
                close_right - 16.0,
                close_top,
                close_right,
                close_top + 16.0,
            ));
            x += w + TAB_GAP;
        }
        let act_size = self.actions.layout_child(ctx, &child_bc);
        let act_y = ((TAB_H - act_size.height) * 0.5).max(0.0);
        self.actions.set_origin(Point::new(x, act_y));
        self.actions_rect = Rect::new(x, act_y, x + act_size.width, act_y + act_size.height);
        let desired = x + act_size.width;
        bc.constrain(Size::new(desired, TAB_H))
    }

    fn paint(
        &mut self,
        ctx: &mut frust::authoring::PaintCtx,
        scene: &mut dyn frust::authoring::PaintScene,
    ) {
        for pod in self.tabs.iter_mut() {
            pod.paint_child(ctx, scene);
        }
        self.actions.paint_child(ctx, scene);
    }

    fn event(
        &mut self,
        ctx: &mut frust::authoring::EventCtx,
        event: &frust::authoring::InputEvent,
    ) -> frust::authoring::EventResult {
        use frust::authoring::{EventResult, InputEvent, PointerButton, PointerPhase};
        // Floated surfaces owned by a tab (its context menu) are addressed by
        // overlay key and broadcast through the main tree. Forward them to the
        // tab pods so their portals see pointer presses, outside-down events
        // and Escape; otherwise the menu paints but never reacts or closes.
        if let InputEvent::Overlay(_) = event {
            for tab in self.tabs.iter_mut() {
                if frust::authoring::route_event_single(tab, ctx, event) == EventResult::Handled {
                    return EventResult::Handled;
                }
            }
            return frust::authoring::route_event_single(&mut self.actions, ctx, event);
        }
        // Once a menu item captures the pointer, the release (and any drag)
        // comes back through the main tree as a plain pointer event. Hand it
        // to the tab portals first while a menu is open, or the item's tap
        // never completes.
        if self.menu_open
            && let InputEvent::Pointer(pe) = event
            && matches!(
                pe.phase,
                PointerPhase::Move | PointerPhase::Up | PointerPhase::Cancel
            )
        {
            for tab in self.tabs.iter_mut() {
                if frust::authoring::route_event_single(tab, ctx, event) == EventResult::Handled {
                    return EventResult::Handled;
                }
            }
        }
        if let InputEvent::Pointer(pe) = event {
            match pe.phase {
                PointerPhase::Down if pe.button == PointerButton::Secondary => {
                    if let Some(i) = self.tab_at(pe.position) {
                        (self.on_action)(ctx, TabStripAction::Context { index: i });
                        ctx.request_redraw();
                        return EventResult::Handled;
                    }
                    return EventResult::Ignored;
                }
                PointerPhase::Down if pe.button == PointerButton::Primary => {
                    if let Some(i) = self.tab_at(pe.position) {
                        let on_close = self
                            .close_rects
                            .get(i)
                            .is_some_and(|r| r.contains(pe.position));
                        self.press = Some(TabStripPress {
                            index: i,
                            start_x: pe.position.x,
                            on_close,
                            dragging: false,
                        });
                        self.drag_index = None;
                        ctx.capture_pointer();
                        ctx.set_cursor(CursorIcon::Pointer);
                        ctx.request_redraw();
                        return EventResult::Handled;
                    }
                    if self.actions_rect.contains(pe.position) {
                        return frust::authoring::route_event_single(&mut self.actions, ctx, event);
                    }
                    return EventResult::Ignored;
                }
                PointerPhase::Move => {
                    if let Some(press) = self.press.as_mut() {
                        if !press.on_close
                            && !press.dragging
                            && (pe.position.x - press.start_x).abs() >= 4.0
                        {
                            press.dragging = true;
                            self.drag_index = Some(press.index);
                            ctx.capture_pointer();
                        }
                        if press.dragging {
                            let from = self.drag_index.unwrap_or(press.index);
                            let target = self.drop_index(pe.position.x);
                            if !self.tab_rects.is_empty() && target != from {
                                self.drag_index = Some(target);
                                (self.on_action)(
                                    ctx,
                                    TabStripAction::Reorder { from, to: target },
                                );
                                ctx.request_layout();
                                ctx.request_redraw();
                            }
                            ctx.set_cursor(CursorIcon::Grabbing);
                            return EventResult::Handled;
                        }
                        ctx.set_cursor(CursorIcon::Pointer);
                        return EventResult::Handled;
                    }
                    if self.actions_rect.contains(pe.position) {
                        return frust::authoring::route_event_single(&mut self.actions, ctx, event);
                    }
                    if let Some(i) = self.tab_at(pe.position) {
                        ctx.set_cursor(CursorIcon::Pointer);
                        let _ = frust::authoring::route_event_single(&mut self.tabs[i], ctx, event);
                        return EventResult::Handled;
                    }
                    return EventResult::Ignored;
                }
                PointerPhase::Up => {
                    if let Some(press) = self.press.take() {
                        let ctrl = ctx.modifiers().ctrl;
                        self.drag_index = None;
                        if !press.dragging {
                            if press.on_close {
                                if self
                                    .close_rects
                                    .get(press.index)
                                    .is_some_and(|r| r.contains(pe.position))
                                {
                                    (self.on_action)(ctx, TabStripAction::Close(press.index));
                                }
                            } else if self
                                .tab_rects
                                .get(press.index)
                                .is_some_and(|r| r.contains(pe.position))
                            {
                                (self.on_action)(
                                    ctx,
                                    TabStripAction::Click {
                                        index: press.index,
                                        ctrl,
                                    },
                                );
                            }
                        }
                        ctx.request_redraw();
                        return EventResult::Handled;
                    }
                    if self.actions_rect.contains(pe.position) {
                        return frust::authoring::route_event_single(&mut self.actions, ctx, event);
                    }
                    return EventResult::Ignored;
                }
                PointerPhase::Cancel => {
                    if self.press.take().is_some() {
                        self.drag_index = None;
                        ctx.request_redraw();
                        return EventResult::Handled;
                    }
                }
                _ => {}
            }
        }
        frust::authoring::route_event_single(&mut self.actions, ctx, event)
    }

    fn semantics(&self, ctx: &mut frust::authoring::SemanticsCtx) {
        for pod in &self.tabs {
            pod.semantics_child(ctx);
        }
        self.actions.semantics_child(ctx);
    }

    fn hit_test_self(&self) -> bool {
        true
    }

    frust::authoring::visit_children!(tabs, actions);
}

fn tab_ctx_sep(pal: &Palette) -> AnyView<State> {
    any(Padding(
        inset(0.0, 3.0, 0.0, 3.0),
        SizedBox(Some(236.0), Some(1.0))
            .child(colored_box::<State>().fill(pal.border).expand()),
    ))
}

fn tab_ctx_item(
    label: String,
    key: String,
    icon: Option<StrokedIconSource>,
    enabled: bool,
    hover: &Option<String>,
    pal: &Palette,
    on_press: impl Fn(&mut State) + 'static,
) -> AnyView<State> {
    let p = *pal;
    let hov = is_hover(hover, &key);
    let bg = if enabled && hov { p.hover } else { p.panel };
    let fg = if enabled { p.text } else { p.muted };
    let mut content = row().cross_axis(CrossAxisAlignment::Center).gap(8.0);
    if let Some(ic) = icon {
        content = content.child(any(
            frust::icon(ic).size(15.0).stroke_width(1.8).color(fg),
        ));
    } else {
        content = content.child(any(SizedBox(Some(15.0), Some(15.0)).child(
            colored_box::<State>().fill(clear()).expand(),
        )));
    }
    content = content.child(any(text(label).size(12.5).color(fg)));
    let view = SizedBox(Some(236.0), Some(31.0)).child(
        GestureDetector(
            container(Padding(
                inset(10.0, 0.0, 10.0, 0.0),
                Align(Alignment::new(-1.0, 0.0), content),
            ))
            .fill(bg),
        )
        .on_tap(move |s: &mut State| {
            if enabled {
                s.tab_menu = None;
                s.hover = None;
                on_press(s);
            }
        }),
    );
    hover_wrap(any(view), key)
}

fn tab_ctx_top_row(id: u64, hover: &Option<String>, pal: &Palette, lang: Lang) -> AnyView<State> {
    let p = *pal;
    let save_key = "tctx-save".to_string();
    let saveas_key = "tctx-saveas".to_string();
    let save_hov = is_hover(hover, &save_key);
    let saveas_hov = is_hover(hover, &saveas_key);
    let save_content = row()
        .cross_axis(CrossAxisAlignment::Center)
        .gap(8.0)
        .child(any(
            frust::icon(icons::SAVE)
                .size(15.0)
                .stroke_width(1.8)
                .color(p.text),
        ))
        .child(any(
            text(t(lang, "保存").to_string())
                .size(12.5)
                .color(p.text),
        ));
    let left = SizedBox(Some(149.0), Some(32.0)).child(
        GestureDetector(
            container(Padding(
                inset(10.0, 0.0, 10.0, 0.0),
                Align(Alignment::new(-1.0, 0.0), save_content),
            ))
            .fill(if save_hov { p.hover } else { p.panel }),
        )
        .on_tap(move |s: &mut State| {
            s.tab_menu = None;
            s.hover = None;
            s.save_doc_id(id);
        }),
    );
    let left = hover_wrap(any(left), save_key);
    let right = SizedBox(Some(86.0), Some(32.0)).child(
        GestureDetector(
            container(Align(
                Alignment::CENTER,
                text(t(lang, "另存为").to_string())
                    .size(12.5)
                    .color(p.text),
            ))
            .fill(if saveas_hov { p.hover } else { p.panel }),
        )
        .on_tap(move |s: &mut State| {
            s.tab_menu = None;
            s.hover = None;
            s.save_as_doc_id(id);
        }),
    );
    let right = hover_wrap(any(right), saveas_key);
    let sep = SizedBox(Some(1.0), Some(18.0)).child(
        colored_box::<State>().fill(p.border).expand(),
    );
    any(row()
        .cross_axis(CrossAxisAlignment::Center)
        .child(left)
        .child(any(sep))
        .child(right))
}

fn tab_ctx_bottom_cell(
    label: String,
    key: String,
    enabled: bool,
    hover: &Option<String>,
    pal: &Palette,
    on_press: impl Fn(&mut State) + 'static,
) -> AnyView<State> {
    let p = *pal;
    let hov = is_hover(hover, &key);
    let bg = if enabled && hov { p.hover } else { p.panel };
    let fg = if enabled { p.text } else { p.muted };
    let view = SizedBox(Some(78.0), Some(30.0)).child(
        GestureDetector(
            container(Align(
                Alignment::CENTER,
                text(label).size(12.0).color(fg),
            ))
            .fill(bg),
        )
        .on_tap(move |s: &mut State| {
            if enabled {
                s.tab_menu = None;
                s.hover = None;
                on_press(s);
            }
        }),
    );
    hover_wrap(any(view), key)
}

/// WPS-style document tab context menu: save/save-as header, file actions,
/// pin / properties / open-in-new-window, close and batch-close footer.
fn tab_context_menu(state: &State, pal: &Palette, id: u64) -> AnyView<State> {
    let p = *pal;
    let lang = state.lang;
    let hover = &state.hover;
    if state.doc_index_by_id(id).is_none() {
        return any(SizedBox(Some(1.0), Some(1.0)));
    }
    let idx = state.doc_index_by_id(id).unwrap();
    let saved = state.docs[idx].path.is_some();
    let pinned = state.docs[idx].pinned;
    let has_other = state.docs.len() > 1;
    let has_right = idx + 1 < state.docs.len();
    let mut items: Vec<AnyView<State>> = Vec::new();
    items.push(tab_ctx_top_row(id, hover, pal, lang));
    items.push(tab_ctx_sep(pal));
    items.push(tab_ctx_item(
        t(lang, "打开文件位置").to_string(),
        "tctx-location".into(),
        None,
        saved,
        hover,
        pal,
        move |s: &mut State| s.open_doc_location(id),
    ));
    items.push(tab_ctx_item(
        t(lang, "导出为…").to_string(),
        "tctx-export".into(),
        None,
        true,
        hover,
        pal,
        move |s: &mut State| s.dialog = Some(Dialog::Export),
    ));
    items.push(tab_ctx_sep(pal));
    items.push(tab_ctx_item(
        t(lang, "属性").to_string(),
        "tctx-props".into(),
        None,
        true,
        hover,
        pal,
        move |s: &mut State| s.dialog = Some(Dialog::DocProperties(id)),
    ));
    items.push(tab_ctx_item(
        t(
            lang,
            if pinned {
                "取消固定标签"
            } else {
                "固定标签"
            },
        )
        .to_string(),
        "tctx-pin".into(),
        Some(icons::STAR),
        true,
        hover,
        pal,
        move |s: &mut State| s.toggle_doc_pin(id),
    ));
    items.push(tab_ctx_item(
        t(lang, "作为独立窗口显示").to_string(),
        "tctx-newwin".into(),
        None,
        true,
        hover,
        pal,
        move |s: &mut State| s.open_doc_in_new_window(id),
    ));
    items.push(tab_ctx_sep(pal));
    items.push(tab_ctx_item(
        t(lang, "关闭").to_string(),
        "tctx-close".into(),
        Some(icons::X),
        true,
        hover,
        pal,
        move |s: &mut State| s.request_close_id(id),
    ));
    let sep = || {
        any(SizedBox(Some(1.0), Some(14.0)).child(
            colored_box::<State>().fill(p.border).expand(),
        ))
    };
    let bottom = row()
        .cross_axis(CrossAxisAlignment::Center)
        .child(tab_ctx_bottom_cell(
            t(lang, "关闭其他").to_string(),
            "tctx-close-others".into(),
            has_other,
            hover,
            pal,
            move |s: &mut State| s.close_other_tabs(id),
        ))
        .child(sep())
        .child(tab_ctx_bottom_cell(
            t(lang, "右侧").to_string(),
            "tctx-close-right".into(),
            has_right,
            hover,
            pal,
            move |s: &mut State| s.close_tabs_to_right(id),
        ))
        .child(sep())
        .child(tab_ctx_bottom_cell(
            t(lang, "全部").to_string(),
            "tctx-close-all".into(),
            !state.docs.is_empty(),
            hover,
            pal,
            move |s: &mut State| s.close_all_tabs(),
        ));
    items.push(any(bottom));
    menu_panel(items, pal, 244.0)
}

fn doc_tabs(state: &State, pal: &Palette) -> AnyView<State> {
    let hover = &state.hover;
    let p = *pal;
    let mut tabs: Vec<AnyView<State>> = Vec::new();
    for (i, doc) in state.docs.iter().enumerate() {
        let active = i == state.active;
        let selected = state.tab_selection.contains(&doc.id);
        let tab_id = doc.id;
        let pinned = doc.pinned;
        let bg = if selected {
            p.accent_weak
        } else if active {
            p.paper
        } else if is_hover(hover, &format!("doctab-{i}")) {
            p.hover
        } else {
            clear()
        };
        let fg = if selected {
            p.accent
        } else if active {
            p.text
        } else {
            p.muted
        };
        let title = doc.title(state.lang);
        let dirty = doc.is_dirty();
        let title_view = if active || selected {
            text(title).size(11.5).color(fg).weight(FontWeight::LIGHT)
        } else {
            text(title).size(11.5).color(fg)
        };
        // File icon matches the 0.47 dom-tab-icon: accent when active/selected,
        // muted otherwise.
        let tab_icon = frust::icon(icons::FILE_TEXT)
            .size(14.0)
            .stroke_width(1.8)
            .color(if active || selected { p.accent } else { p.muted });
        let mut tab_row = row()
            .cross_axis(CrossAxisAlignment::Center)
            .gap(5.0)
            .child(any(tab_icon));
        if pinned {
            tab_row = tab_row.child(any(
                frust::icon(icons::STAR)
                    .size(11.5)
                    .stroke_width(1.8)
                    .color(if active || selected { p.accent } else { p.muted }),
            ));
        }
        tab_row = tab_row.child(any(title_view));
        if dirty {
            tab_row = tab_row.child(any(text("●".to_string()).size(7.0).color(p.dirty)));
        }
        let close_key = format!("doctab-x-{i}");
        let close_hov = is_hover(hover, &close_key);
        let close_body = SizedBox(Some(16.0), Some(16.0)).child(
            container(Align(
                Alignment::CENTER,
                frust::icon(icons::X)
                    .size(10.0)
                    .stroke_width(2.0)
                    .color(if close_hov { p.text } else { p.muted }),
            ))
            .fill(if close_hov { p.hover_strong } else { clear() })
            .radius(4.0),
        );
        let close = hover_wrap(any(close_body), close_key);
        tab_row = tab_row.child(any(close));
        let border_color = if selected {
            p.accent
        } else if active {
            p.border
        } else {
            clear()
        };
        let inner = container(Align(
            Alignment::CENTER,
            Padding(inset(10.0, 3.0, 8.0, 0.0), tab_row),
        ))
        .fill(bg)
        // Rounded top corners, square bottom corners flush with the title bar
        // separator (0.47 dom-tab shape).
        .radius(frust::authoring::CornerRadii::new(6.0, 6.0, 0.0, 0.0))
        .border(border_color, 1.0);
        let tab_menu = if state.tab_menu == Some(tab_id) {
            Some(tab_context_menu(state, pal, tab_id))
        } else {
            None
        };
        let tab_body = any(SizedBox(None, Some(31.0)).child(inner));
        let tab_view = overlay_portal(tab_body)
            .overlay(tab_menu)
            .placement(OverlayPlacement::on(OverlaySide::Bottom))
            .on_outside_tap(|s: &mut State| {
                s.tab_menu = None;
                s.hover = None;
            })
            .on_escape(|s: &mut State| {
                s.tab_menu = None;
                s.hover = None;
            });
        tabs.push(any(tab_view));
    }

    let new_menu_open = state.popup == Popup::NewTab;
    let new_menu: Option<AnyView<State>> = if new_menu_open {
        Some(menu_panel(
            vec![
                menu_item(
                    t(state.lang, "新建文件").to_string(),
                    "Ctrl+N".into(),
                    "nt-new".into(),
                    true,
                    hover,
                    pal,
                    |s: &mut State| s.new_blank(),
                ),
                menu_item(
                    t(state.lang, "打开文件").to_string(),
                    "Ctrl+O".into(),
                    "nt-open".into(),
                    true,
                    hover,
                    pal,
                    |s: &mut State| s.open_files(),
                ),
                menu_item(
                    t(state.lang, "关闭当前页签").to_string(),
                    "Ctrl+W".into(),
                    "nt-close".into(),
                    true,
                    hover,
                    pal,
                    |s: &mut State| {
                        let i = s.active;
                        s.request_close(i);
                    },
                ),
            ],
            pal,
            230.0,
        ))
    } else {
        None
    };

    let plus = any(SizedBox(Some(29.0), Some(24.0)).child(
        container(GestureDetector(Align(
            Alignment::CENTER,
            frust::icon(icons::PLUS)
                .size(15.0)
                .stroke_width(2.0)
                .color(p.muted),
        ))
        .on_tap(|s: &mut State| s.new_blank()))
        .fill(clear()),
    ));
    let more_btn = any(SizedBox(Some(19.0), Some(24.0)).child(
        container(GestureDetector(Align(
            Alignment::CENTER,
            frust::icon(icons::CHEVRON_DOWN)
                .size(14.0)
                .stroke_width(2.0)
                .color(p.muted),
        ))
        .on_tap(|s: &mut State| {
            s.popup = if s.popup == Popup::NewTab {
                Popup::None
            } else {
                Popup::NewTab
            };
        }))
        .fill(clear()),
    ));
    let more = overlay_portal(more_btn)
        .overlay(new_menu)
        .placement(OverlayPlacement::on(OverlaySide::Bottom))
        .on_outside_tap(|s: &mut State| {
            if s.popup == Popup::NewTab {
                s.popup = Popup::None;
            }
        })
        .on_escape(|s: &mut State| s.popup = Popup::None);

    let action_divider = SizedBox(Some(1.0), Some(24.0)).child(
        colored_box::<State>().fill(p.border).expand(),
    );
    let actions = container(
        row()
            .cross_axis(CrossAxisAlignment::Center)
            .child(plus)
            .child(any(action_divider))
            .child(any(more)),
    )
    .fill(p.panel)
    .radius(6.0)
    .border(p.border, 1.0);

    let on_action: frust::authoring::TypedArgCallback<State, TabStripAction> =
        Rc::new(|s: &mut State, action| match action {
            TabStripAction::Click { index, ctrl } => s.click_doc_tab(index, ctrl),
            TabStripAction::Context { index } => s.show_tab_menu(index),
            TabStripAction::Close(index) => s.request_close(index),
            TabStripAction::Reorder { from, to } => s.move_doc_tab(from, to),
        });
    any(DocTabStrip {
        tabs,
        actions: any(Padding(inset(4.0, 0.0, 0.0, 0.0), actions)),
        on_action,
        menu_open: state.tab_menu.is_some(),
    })
}

// ---------------------------------------------------------------------------
// Ribbon
// ---------------------------------------------------------------------------

/// Window-space Y of the ribbon column (title bar height 36 + 1 px border).
const RIBBON_CHROME_TOP: f64 = 37.0;

/// Transparent wrapper around the whole ribbon column (tab row + ribbon
/// panel). It intercepts secondary-button pointer downs so a right-click
/// anywhere on the ribbon opens the context menu at the cursor, then forwards
/// every other event to the real ribbon.
/// Full-window OS file-drop target: dropping one or more files onto the window
/// opens them through the same path as File → Open.
struct FileDropTarget<State: 'static> {
    child: AnyView<State>,
    on_drop: frust::authoring::TypedArgCallback<State, Vec<std::path::PathBuf>>,
}

struct FileDropTargetWidget {
    child: frust::authoring::ChildPod,
    on_drop: frust::authoring::ErasedArgCallback<Vec<std::path::PathBuf>>,
}

impl<State: 'static> frust::View<State> for FileDropTarget<State> {
    type Element = FileDropTargetWidget;

    fn build(&self, ctx: &mut frust::authoring::BuildCtx<'_>) -> FileDropTargetWidget {
        FileDropTargetWidget {
            child: frust::authoring::build_child(&self.child, ctx),
            on_drop: frust::authoring::erase_callback_arg(&self.on_drop),
        }
    }

    fn rebuild(
        &self,
        prev: &Self,
        element: &mut FileDropTargetWidget,
        ctx: &mut frust::authoring::BuildCtx<'_>,
    ) -> frust::authoring::ChangeFlags {
        element.on_drop = frust::authoring::erase_callback_arg(&self.on_drop);
        frust::authoring::rebuild_child(&prev.child, &self.child, &mut element.child, ctx)
    }

    fn teardown(&self, element: &mut FileDropTargetWidget, ctx: &mut frust::authoring::BuildCtx<'_>) {
        frust::authoring::teardown_child(&self.child, &mut element.child, ctx);
    }
}

impl frust::authoring::Widget for FileDropTargetWidget {
    fn layout(
        &mut self,
        ctx: &mut frust::authoring::LayoutCtx,
        bc: &frust::authoring::BoxConstraints,
    ) -> frust::kurbo::Size {
        self.child.set_origin(frust::kurbo::Point::ZERO);
        self.child.layout_child(ctx, bc)
    }

    fn paint(
        &mut self,
        ctx: &mut frust::authoring::PaintCtx,
        scene: &mut dyn frust::authoring::PaintScene,
    ) {
        self.child.paint_child(ctx, scene);
    }

    fn event(
        &mut self,
        ctx: &mut frust::authoring::EventCtx,
        event: &frust::authoring::InputEvent,
    ) -> frust::authoring::EventResult {
        use frust::authoring::{FileDropPhase, InputEvent};
        if let InputEvent::FileDrop(drop) = event {
            match drop.phase {
                FileDropPhase::Drop => {
                    if !drop.paths.is_empty() {
                        (self.on_drop)(ctx, drop.paths.clone());
                    }
                    return frust::authoring::EventResult::Handled;
                }
                FileDropPhase::Hover => return frust::authoring::EventResult::Handled,
                FileDropPhase::Cancel | FileDropPhase::Ended => {}
            }
        }
        frust::authoring::route_event_single(&mut self.child, ctx, event)
    }

    fn semantics(&self, ctx: &mut frust::authoring::SemanticsCtx) {
        self.child.semantics_child(ctx);
    }

    fn hit_test_self(&self) -> bool {
        true
    }

    fn visit_children(&self, visitor: &mut dyn FnMut(&frust::authoring::ChildPod)) {
        visitor(&self.child);
    }
}

struct RibbonRightClick<State: 'static> {
    child: AnyView<State>,
    on_context: frust::authoring::TypedArgCallback<State, (f64, f64)>,
}

struct RibbonRightClickWidget {
    child: frust::authoring::ChildPod,
    on_context: frust::authoring::ErasedArgCallback<(f64, f64)>,
}

impl<State: 'static> frust::View<State> for RibbonRightClick<State> {
    type Element = RibbonRightClickWidget;

    fn build(&self, ctx: &mut frust::authoring::BuildCtx<'_>) -> RibbonRightClickWidget {
        RibbonRightClickWidget {
            child: frust::authoring::build_child(&self.child, ctx),
            on_context: frust::authoring::erase_callback_arg(&self.on_context),
        }
    }

    fn rebuild(
        &self,
        prev: &Self,
        element: &mut RibbonRightClickWidget,
        ctx: &mut frust::authoring::BuildCtx<'_>,
    ) -> frust::authoring::ChangeFlags {
        element.on_context = frust::authoring::erase_callback_arg(&self.on_context);
        frust::authoring::rebuild_child(&prev.child, &self.child, &mut element.child, ctx)
    }

    fn teardown(&self, element: &mut RibbonRightClickWidget, ctx: &mut frust::authoring::BuildCtx<'_>) {
        frust::authoring::teardown_child(&self.child, &mut element.child, ctx);
    }
}

impl frust::authoring::Widget for RibbonRightClickWidget {
    fn layout(
        &mut self,
        ctx: &mut frust::authoring::LayoutCtx,
        bc: &frust::authoring::BoxConstraints,
    ) -> frust::kurbo::Size {
        self.child.set_origin(frust::kurbo::Point::ZERO);
        self.child.layout_child(ctx, bc)
    }

    fn paint(
        &mut self,
        ctx: &mut frust::authoring::PaintCtx,
        scene: &mut dyn frust::authoring::PaintScene,
    ) {
        self.child.paint_child(ctx, scene);
    }

    fn event(
        &mut self,
        ctx: &mut frust::authoring::EventCtx,
        event: &frust::authoring::InputEvent,
    ) -> frust::authoring::EventResult {
        use frust::authoring::{InputEvent, PointerButton, PointerPhase};
        if let InputEvent::Pointer(pe) = event
            && pe.phase == PointerPhase::Down
            && pe.button == PointerButton::Secondary
        {
            let pos = (pe.position.x, pe.position.y);
            (self.on_context)(ctx, pos);
            return frust::authoring::EventResult::Handled;
        }
        frust::authoring::route_event_single(&mut self.child, ctx, event)
    }

    fn semantics(&self, ctx: &mut frust::authoring::SemanticsCtx) {
        self.child.semantics_child(ctx);
    }

    fn hit_test_self(&self) -> bool {
        true
    }

    fn visit_children(&self, visitor: &mut dyn FnMut(&frust::authoring::ChildPod)) {
        visitor(&self.child);
    }
}

fn ribbon(state: &State, pal: &Palette) -> AnyView<State> {
    let p = *pal;
    let caption_h = if state.ribbon_options.show_group_labels {
        RIBBON_CAPTION_HEIGHT
    } else {
        0.0
    };
    let mut col = column()
        .cross_axis(CrossAxisAlignment::Stretch)
        .child(any(ribbon_tabs(state, pal)))
        .child(any(SizedBox(None, Some(1.0)).child(
            colored_box::<State>().fill(p.border).expand(),
        )));
    if !state.ribbon_collapsed {
        let mut items: Vec<AnyView<State>> = Vec::new();
        match state.tab {
            Tab::Home => home_tab(state, pal, &mut items),
            Tab::Insert => insert_tab(state, pal, &mut items),
            Tab::View => view_tab(state, pal, &mut items),
            Tab::Table => table_tab(state, pal, &mut items),
            Tab::Help => help_tab(state, pal, &mut items),
        }
        let strip = RibbonScroll {
            child: any(
                row()
                    .cross_axis(CrossAxisAlignment::Stretch)
                    .children(items),
            ),
            track: p.border,
            thumb: p.muted,
            reset_key: state.tab as u8,
        };
        let content = Padding(inset(0.0, 0.0, 0.0, 0.0), strip);
        let bg = any(colored_box::<State>().fill(p.panel).expand());
        col = col.child(any(SizedBox(
            None,
            Some(RIBBON_CONTENT_HEIGHT + caption_h),
        )
        .child(Stack((bg, any(content))))));
        col = col.child(any(SizedBox(None, Some(1.0)).child(
            colored_box::<State>().fill(p.border).expand(),
        )));
    }
    let catcher = RibbonRightClick {
        child: any(col),
        on_context: Rc::new(|s: &mut State, (x, y): (f64, f64)| {
            s.ribbon_menu = Some((x, y + RIBBON_CHROME_TOP));
            s.tab_menu = None;
            s.hover = None;
            s.popup = Popup::None;
            s.hover = None;
        }),
    };
    // Auto-hide collapses the ribbon as soon as the pointer leaves it while
    // the option is on and not pinned. Menus/popups opened from the ribbon
    // keep it open until they are dismissed.
    let shell = mouse_region(any(catcher))
        .on_enter(|_s: &mut State| {})
        .on_exit(|s: &mut State| {
            if s.ribbon_options.auto_hide
                && !s.ribbon_options.pinned
                && !s.ribbon_collapsed
                && s.ribbon_menu.is_none()
                && s.popup == Popup::None
            {
                s.ribbon_collapsed = true;
                s.ribbon_last_tab_click = None;
                s.save_prefs();
            }
        });
    any(shell)
}

/// Positions the ribbon context menu at a window-space point, clamped to the
/// viewport so the menu never runs off-screen. The layer itself is transparent
/// to hit testing (only the menu child receives clicks); a full-window scrim
/// below it dismisses the menu on an outside click.
struct FloatingMenuAt<State: 'static> {
    x: f64,
    y: f64,
    child: AnyView<State>,
}

struct FloatingMenuAtWidget {
    x: f64,
    y: f64,
    child: frust::authoring::ChildPod,
}

impl<State: 'static> frust::View<State> for FloatingMenuAt<State> {
    type Element = FloatingMenuAtWidget;

    fn build(&self, ctx: &mut frust::authoring::BuildCtx<'_>) -> FloatingMenuAtWidget {
        FloatingMenuAtWidget {
            x: self.x,
            y: self.y,
            child: frust::authoring::build_child(&self.child, ctx),
        }
    }

    fn rebuild(
        &self,
        prev: &Self,
        element: &mut FloatingMenuAtWidget,
        ctx: &mut frust::authoring::BuildCtx<'_>,
    ) -> frust::authoring::ChangeFlags {
        let mut flags = frust::authoring::ChangeFlags::NONE;
        if (prev.x - self.x).abs() > 0.001 || (prev.y - self.y).abs() > 0.001 {
            element.x = self.x;
            element.y = self.y;
            flags |= frust::authoring::ChangeFlags::LAYOUT;
        }
        flags |= frust::authoring::rebuild_child(&prev.child, &self.child, &mut element.child, ctx);
        flags
    }

    fn teardown(&self, element: &mut FloatingMenuAtWidget, ctx: &mut frust::authoring::BuildCtx<'_>) {
        frust::authoring::teardown_child(&self.child, &mut element.child, ctx);
    }
}

impl frust::authoring::Widget for FloatingMenuAtWidget {
    fn layout(
        &mut self,
        ctx: &mut frust::authoring::LayoutCtx,
        bc: &frust::authoring::BoxConstraints,
    ) -> frust::kurbo::Size {
        use frust::kurbo::{Point, Size};
        let full_w = if bc.max().width.is_finite() {
            bc.max().width
        } else {
            self.x + 260.0
        };
        let full_h = if bc.max().height.is_finite() {
            bc.max().height
        } else {
            self.y + 360.0
        };
        let menu_bc = frust::authoring::BoxConstraints::loose(Size::new(full_w, full_h));
        let child_size = self.child.layout_child(ctx, &menu_bc);
        let x = self.x.clamp(4.0, (full_w - child_size.width - 6.0).max(4.0));
        let y = self.y.clamp(4.0, (full_h - child_size.height - 6.0).max(4.0));
        self.child.set_origin(Point::new(x, y));
        bc.constrain(Size::new(full_w, full_h))
    }

    fn paint(
        &mut self,
        ctx: &mut frust::authoring::PaintCtx,
        scene: &mut dyn frust::authoring::PaintScene,
    ) {
        self.child.paint_child(ctx, scene);
    }

    fn event(
        &mut self,
        ctx: &mut frust::authoring::EventCtx,
        event: &frust::authoring::InputEvent,
    ) -> frust::authoring::EventResult {
        frust::authoring::route_event_single(&mut self.child, ctx, event)
    }

    fn semantics(&self, ctx: &mut frust::authoring::SemanticsCtx) {
        self.child.semantics_child(ctx);
    }

    fn hit_test_self(&self) -> bool {
        false
    }

    fn visit_children(&self, visitor: &mut dyn FnMut(&frust::authoring::ChildPod)) {
        visitor(&self.child);
    }
}

fn rc_toggle_show_ribbon(s: &mut State) {
    s.ribbon_collapsed = !s.ribbon_collapsed;
    s.ribbon_last_tab_click = None;
    s.save_prefs();
}
fn rc_toggle_labels(s: &mut State) {
    s.ribbon_options.show_labels = !s.ribbon_options.show_labels;
    s.save_prefs();
}
fn rc_toggle_group_labels(s: &mut State) {
    s.ribbon_options.show_group_labels = !s.ribbon_options.show_group_labels;
    s.save_prefs();
}
fn rc_toggle_center(s: &mut State) {
    s.ribbon_options.center = !s.ribbon_options.center;
    s.save_prefs();
}
fn rc_toggle_auto_hide(s: &mut State) {
    let next = !s.ribbon_options.auto_hide;
    s.ribbon_options.auto_hide = next;
    if next {
        s.ribbon_options.pinned = false;
    }
    s.save_prefs();
}
fn rc_toggle_pinned(s: &mut State) {
    let next = !s.ribbon_options.pinned;
    s.ribbon_options.pinned = next;
    if next {
        s.ribbon_options.auto_hide = false;
    }
    s.save_prefs();
}

/// 0.47 ribbon context menu (matches the supplied reference screenshot):
/// six checkable display options, layout chips 标准 / 紧凑 / 两行, group-order
/// chips 默认 / 编辑优先 / 样式优先, and an auto-save footer hint.
fn ribbon_context_menu(state: &State, pal: &Palette) -> AnyView<State> {
    let p = *pal;
    let lang = state.lang;
    let hover = &state.hover;
    let mut rows: Vec<AnyView<State>> = Vec::new();

    let toggles: [(bool, &'static str, &'static str, fn(&mut State)); 6] = [
        (
            !state.ribbon_collapsed,
            "显示功能区",
            "rc-show-ribbon",
            rc_toggle_show_ribbon,
        ),
        (
            state.ribbon_options.show_labels,
            "显示功能区按钮名",
            "rc-show-labels",
            rc_toggle_labels,
        ),
        (
            state.ribbon_options.show_group_labels,
            "显示功能分组名",
            "rc-show-group-labels",
            rc_toggle_group_labels,
        ),
        (
            state.ribbon_options.center,
            "功能区按钮居中",
            "rc-center",
            rc_toggle_center,
        ),
        (
            state.ribbon_options.auto_hide,
            "功能区自动折叠",
            "rc-auto-hide",
            rc_toggle_auto_hide,
        ),
        (
            state.ribbon_options.pinned,
            "锁定显示不自动折叠",
            "rc-pinned",
            rc_toggle_pinned,
        ),
    ];
    for (checked, zh, key_static, action) in toggles {
        let key = key_static.to_string();
        let hov = is_hover(hover, &key);
        let check_view: AnyView<State> = if checked {
            any(
                frust::icon(icons::CHECK)
                    .size(12.0)
                    .stroke_width(2.0)
                    .color(p.accent),
            )
        } else {
            any(SizedBox(Some(12.0), Some(12.0)))
        };
        let inner = row()
            .cross_axis(CrossAxisAlignment::Center)
            .gap(6.0)
            .child(any(SizedBox(Some(14.0), Some(14.0)).child(Align(
                Alignment::CENTER,
                check_view,
            ))))
            .child(any(text(t(lang, zh)).size(12.0).color(p.text)));
        let body = SizedBox(Some(236.0), Some(29.0)).child(
            container(Padding(
                inset(7.0, 0.0, 0.0, 0.0),
                Align(Alignment::new(-1.0, 0.0), inner),
            ))
            .fill(if hov { p.hover } else { clear() })
            .radius(4.0),
        );
        let btn = GestureDetector(body).on_tap(move |s: &mut State| {
            s.ribbon_menu = None;
            s.hover = None;
            action(s);
        });
        rows.push(hover_wrap(any(btn), key));
    }

    rows.push(any(SizedBox(Some(236.0), Some(13.0)).child(Padding(
        inset(3.0, 6.0, 3.0, 6.0),
        colored_box::<State>().fill(p.border).expand(),
    ))));

    // Section heading + three equal choice chips.
    let section =
        |heading: &'static str,
         choices: &[(&'static str, &'static str)],
         active: usize,
         kind: u8,
         rows: &mut Vec<AnyView<State>>| {
            rows.push(any(SizedBox(Some(236.0), Some(23.0)).child(Padding(
                inset(7.0, 0.0, 0.0, 0.0),
                Align(
                    Alignment::new(-1.0, 0.35),
                    text(t(lang, heading)).size(10.5).color(p.muted),
                ),
            ))));
            let mut chips: Vec<AnyView<State>> = Vec::new();
            for (idx, (zh, key_static)) in choices.iter().enumerate() {
                let is_active = idx == active;
                let key = key_static.to_string();
                let hov = is_hover(hover, &key);
                let bg = if is_active {
                    p.accent_weak
                } else if hov {
                    p.hover
                } else {
                    p.panel
                };
                let fg = if is_active { p.accent } else { p.text };
                let border = if is_active { p.accent } else { p.border };
                let body = SizedBox(Some(73.333), Some(31.0)).child(Align(
                    Alignment::CENTER,
                    SizedBox(Some(73.333), Some(26.0)).child(
                        container(Align(
                            Alignment::CENTER,
                            text(t(lang, zh)).size(11.0).color(fg),
                        ))
                        .fill(bg)
                        .radius(4.0)
                        .border(border, 1.0),
                    ),
                ));
                let btn = GestureDetector(body).on_tap(move |s: &mut State| {
                    s.hover = None;
                    if kind == 0 {
                        s.ribbon_options.compact = idx == 1;
                        s.ribbon_options.two_row = idx == 2;
                    } else {
                        s.ribbon_options.order = idx;
                    }
                    s.save_prefs();
                });
                chips.push(hover_wrap(any(btn), key));
            }
            rows.push(any(SizedBox(Some(236.0), Some(31.0)).child(Padding(
                inset(4.0, 0.0, 4.0, 0.0),
                row()
                    .cross_axis(CrossAxisAlignment::Center)
                    .gap(4.0)
                    .children(chips),
            ))));
        };
    let layout_idx = if state.ribbon_options.two_row {
        2
    } else if state.ribbon_options.compact {
        1
    } else {
        0
    };
    section(
        "布局方案",
        &[("标准", "rc-layout-std"), ("紧凑", "rc-layout-compact"), ("两行", "rc-layout-two")],
        layout_idx,
        0,
        &mut rows,
    );
    section(
        "分组顺序",
        &[("默认", "rc-order-default"), ("编辑优先", "rc-order-edit"), ("样式优先", "rc-order-style")],
        state.ribbon_options.order.min(2),
        1,
        &mut rows,
    );
    rows.push(any(SizedBox(Some(236.0), Some(24.0)).child(Padding(
        inset(7.0, 3.0, 0.0, 0.0),
        Align(
            Alignment::new(-1.0, -0.55),
            text(t(lang, "右键功能区可再次打开设置会自动保存"))
                .size(10.0)
                .color(p.muted),
        ),
    ))));

    let panel = container(Padding(
        inset(7.0, 7.0, 7.0, 7.0),
        column()
            .cross_axis(CrossAxisAlignment::Start)
            .children(rows),
    ))
    .fill(p.panel)
    .radius(8.0)
    .border(p.border, 1.0);
    any(SizedBox(Some(250.0), None).child(panel))
}

fn ribbon_tab_item(
    state: &State,
    pal: &Palette,
    tab: Tab,
    tab_label: &'static str,
) -> AnyView<State> {
    let hover = &state.hover;
    let p = *pal;
    let active = state.tab == tab;
    let key = format!("rtab-{tab_label}");
    let hov = is_hover(hover, &key);
    let fg = if active {
        p.accent
    } else if hov {
        p.text
    } else {
        p.muted
    };
    let weight = if active {
        FontWeight::LIGHT
    } else {
        FontWeight::LIGHT
    };
    let label = state.tr(tab_label);
    let em: f64 = label
        .chars()
        .map(|c| if (c as u32) >= 0x2E80 { 1.0 } else { 0.56 })
        .sum();
    let width = (em * 12.5 + 28.0).max(57.0);
    let content = container(
        GestureDetector(SizedBox(Some(width), Some(29.0)).child(Align(
            Alignment::CENTER,
            text(label).size(12.5).color(fg).weight(weight),
        )))
        .on_tap(move |s: &mut State| {
            s.activate_ribbon_tab(tab);
        }),
    )
    .fill(if hov && !active { p.hover } else { clear() })
    .radius(4.0);
    let underline = SizedBox(None, Some(2.0)).child(
        Padding(
            inset(1.0, 0.0, 1.0, 0.0),
            colored_box::<State>()
                .fill(if active { p.accent } else { clear() })
                .expand(),
        ),
    );
    let tab_view = SizedBox(Some(width), Some(31.0)).child(
        column()
            .cross_axis(CrossAxisAlignment::Stretch)
            .child(any(content))
            .child(any(underline)),
    );
    hover_wrap(any(tab_view), key)
}
fn ribbon_tabs(state: &State, pal: &Palette) -> AnyView<State> {
    let hover = &state.hover;
    let p = *pal;
    let lang = state.lang;

    // 文件 — plain menu entry (no filled pill), matching 0.47's top menu row.
    let file_open = state.popup == Popup::File;
    let file_hov = is_hover(hover, "rfile");
    let file_btn = container(
        GestureDetector(
            SizedBox(Some(72.0), Some(31.0)).child(
                Padding(
                    inset(6.0, 0.0, 0.0, 3.0),
                    Align(
                        Alignment::new(-1.0, 0.0),
                        row()
                            .cross_axis(CrossAxisAlignment::Center)
                            .gap(6.0)
                            .child(any(
                                frust::icon(icons::MENU)
                                    .size(15.0)
                                    .stroke_width(2.0)
                                    .color(p.text),
                            ))
                            .child(any(
                                text(t(lang, "文件").to_string())
                                    .size(12.5)
                                    .color(p.text)
                                    .weight(FontWeight::LIGHT),
                            )),
                    ),
                ),
            ),
        )
        .on_tap(|s: &mut State| {
            s.popup = if s.popup == Popup::File {
                Popup::None
            } else {
                Popup::File
            };
        }),
    )
    .fill(if file_open || file_hov { p.hover } else { clear() })
    .radius(4.0);
    let file_menu: Option<AnyView<State>> = if file_open {
        Some(file_menu(state, pal))
    } else {
        None
    };
    let file_portal = overlay_portal(hover_wrap(any(file_btn), "rfile".into()))
        .overlay(file_menu)
        .placement(OverlayPlacement::on(OverlaySide::Bottom))
        .on_outside_tap(|s: &mut State| {
            if s.popup == Popup::File {
                s.popup = Popup::None;
            }
        })
        .on_escape(|s: &mut State| s.popup = Popup::None);

    // Language picker: 90 × 24 outlined pill, muted 12.5 px label.
    let lang_open = state.popup == Popup::Lang;
    let lang_btn = container(
        GestureDetector(
            SizedBox(Some(90.0), Some(24.0)).child(
                Padding(
                    inset(10.0, 0.0, 9.0, 0.0),
                    row()
                        .cross_axis(CrossAxisAlignment::Center)
                        .child(any(
                            text(lang.picker_label().to_string())
                                .size(11.0)
                                .color(p.muted),
                        ))
                        .flex(1, filler(clear()))
                        .child(any(
                            frust::icon(icons::CHEVRON_DOWN)
                                .size(12.0)
                                .stroke_width(2.0)
                                .color(p.muted),
                        )),
                ),
            ),
        )
        .on_tap(|s: &mut State| {
            s.popup = if s.popup == Popup::Lang {
                Popup::None
            } else {
                Popup::Lang
            };
        }),
    )
    .fill(p.panel)
    .radius(4.0)
    .border(p.border, 1.0);
    let lang_menu: Option<AnyView<State>> = if lang_open {
        let item = |label: &str, code: &str, key: &str, pal: &Palette, on_press: fn(&mut State)| {
            let p = *pal;
            let hov = is_hover(hover, key);
            let bg = if hov { p.hover } else { p.panel };
            let view = SizedBox(Some(150.0), Some(28.0)).child(
                GestureDetector(
                    container(
                        Align(
                            Alignment::new(-1.0, 0.0),
                            Padding(
                                inset(10.0, 0.0, 10.0, 0.0),
                                text(label.to_string()).size(12.0).color(p.text),
                            ),
                        ),
                    )
                    .fill(bg),
                )
                .on_tap(move |s: &mut State| {
                    s.popup = Popup::None;
                    on_press(s);
                }),
            );
            let _ = code;
            hover_wrap(any(view), key.to_string())
        };
        let items = vec![
            item("跟随系统语言", "", "lang-sys", pal, |s| {
                let l = crate::i18n::detect_lang();
                s.set_lang(l);
            }),
            item("中文", "", "lang-zh", pal, |s| s.set_lang(Lang::Zh)),
            item("English", "", "lang-en", pal, |s| s.set_lang(Lang::En)),
        ];
        Some(menu_panel(items, pal, 158.0))
    } else {
        None
    };
    let lang_portal = overlay_portal(lang_btn)
        .overlay(lang_menu)
        .placement(OverlayPlacement::on(OverlaySide::Bottom))
        .on_outside_tap(|s: &mut State| {
            if s.popup == Popup::Lang {
                s.popup = Popup::None;
            }
        })
        .on_escape(|s: &mut State| s.popup = Popup::None);

    let mut tabs_row: Vec<AnyView<State>> = vec![
        any(file_portal),
        ribbon_tab_item(state, pal, Tab::Home, "开始"),
        ribbon_tab_item(state, pal, Tab::Insert, "插入"),
        ribbon_tab_item(state, pal, Tab::View, "视图"),
    ];
    if state.tab == Tab::Table || state.was_in_table {
        tabs_row.push(ribbon_tab_item(state, pal, Tab::Table, "表格工具"));
    }
    tabs_row.push(ribbon_tab_item(state, pal, Tab::Help, "帮助"));

    let row_view = Padding(
        inset(12.0, 0.0, 8.0, 0.0),
        row()
            .cross_axis(CrossAxisAlignment::Center)
            .children(tabs_row)
            .child(any(SizedBox(Some(5.0), None)))
            .child(any(lang_portal))
            .flex(1, filler(clear())),
    );

    any(
        SizedBox(None, Some(31.0)).child(
            container(row_view)
                .fill(p.panel)
                .expand(),
        ),
    )
}
fn file_menu(state: &State, pal: &Palette) -> AnyView<State> {
    let hover = &state.hover;
    let it = |zh: &'static str, sc: &str, key: &str, pal: &Palette, f: fn(&mut State)| {
        menu_item(
            t(state.lang, zh).to_string(),
            sc.to_string(),
            key.to_string(),
            true,
            hover,
            pal,
            f,
        )
    };
    let sep = |pal: &Palette| {
        any(Padding(
            inset(0.0, 3.0, 0.0, 3.0),
            divider(pal.border),
        ))
    };
    let items = vec![
        it("新建", "Ctrl+N", "fm-new", pal, |s| s.new_blank()),
        it("打开…", "Ctrl+O", "fm-open", pal, |s| s.open_files()),
        it("保存", "Ctrl+S", "fm-save", pal, |s| {
            s.save();
        }),
        it("另存为…", "Ctrl+Shift+S", "fm-saveas", pal, |s| {
            s.save_as();
        }),
        sep(pal),
        it("导出为…", "", "fm-export", pal, |s| s.open_insert(Dialog::Export)),
        it("打印预览", "Ctrl+P", "fm-preview", pal, |s| {
            s.open_print_preview()
        }),
        it("打印", "", "fm-print", pal, |s| s.print_doc()),
        it("页面设置…", "", "fm-page", pal, |s| {
            s.open_insert(Dialog::PageSetup)
        }),
        sep(pal),
        it("退出", "Alt+F4", "fm-exit", pal, |s| s.request_exit()),
    ];
    menu_panel(items, pal, 238.0)
}

// -- Home -------------------------------------------------------------------

fn home_tab(state: &State, pal: &Palette, items: &mut Vec<AnyView<State>>) {
    let start = items.len();
    let hover = &state.hover;
    let fmt = state.doc().editor.formatting();
    let can_undo = state.doc().editor.can_undo();
    let can_redo = state.doc().editor.can_redo();
    let lang = state.lang;

    // 剪贴板: paste-mode select
    let paste_open = state.popup == Popup::PasteMode;
    let paste_label = match state.paste_mode {
        PasteMode::Rich => t(lang, "保留格式"),
        PasteMode::Plain => t(lang, "纯文本"),
        PasteMode::Markdown => "Markdown",
        PasteMode::Image => t(lang, "图片"),
    };
    let paste_btn = GestureDetector(SizedBox(Some(96.0), Some(26.0)).child(
        container(Padding(
            inset(12.0, 0.0, 2.5, 0.0),
            row()
                .cross_axis(CrossAxisAlignment::Center)
                .child(any(
                    text(paste_label.to_string()).size(10.5).color(pal.text),
                ))
                .flex(1, filler(clear()))
                .child(any(
                    frust::icon(icons::CHEVRON_DOWN)
                        .size(16.0)
                        .stroke_width(1.8)
                        .color(pal.muted),
                )),
        ))
        .fill(pal.panel)
        .radius(4.0)
        .border(if paste_open { pal.accent } else { pal.border }, 1.0),
    ))
    .on_tap(|s: &mut State| {
        s.popup = if s.popup == Popup::PasteMode {
            Popup::None
        } else {
            Popup::PasteMode
        };
    });
    let paste_menu: Option<AnyView<State>> = if paste_open {
        let mk = |label: &'static str, hint: &'static str, mode: PasteMode, key: &str| {
            paste_menu_item(
                t(lang, label).to_string(),
                t(lang, hint).to_string(),
                key.to_string(),
                state.paste_mode == mode,
                hover,
                pal,
                move |s: &mut State| s.set_paste_mode(mode),
            )
        };
        Some(menu_panel(
            vec![
                mk("保留格式", "保留网页 / Word 样式", PasteMode::Rich, "pm-rich"),
                mk("纯文本", "只保留文字与换行", PasteMode::Plain, "pm-plain"),
                mk("Markdown", "把源码解析为标题、列表等", PasteMode::Markdown, "pm-md"),
                mk("图片", "把剪贴板图片插入正文", PasteMode::Image, "pm-img"),
            ],
            pal,
            244.0,
        ))
    } else {
        None
    };
    let paste_portal = overlay_portal(paste_btn)
        .overlay(paste_menu)
        .placement(OverlayPlacement::on(OverlaySide::Bottom))
        .on_outside_tap(|s: &mut State| {
            if s.popup == Popup::PasteMode {
                s.popup = Popup::None;
            }
        })
        .on_escape(|s: &mut State| s.popup = Popup::None);
    let paste_cell = SizedBox(Some(96.0), Some(63.0)).child(Padding(
        inset(0.0, 13.0, 0.0, 0.0),
        column()
            .cross_axis(CrossAxisAlignment::Start)
            .gap(2.0)
            .child(any(
                text(t(lang, "粘贴模式").to_string())
                    .size(10.5)
                    .color(pal.muted),
            ))
            .child(any(paste_portal)),
    ));
    items.push(group(state, "剪贴板", pal, vec![any(paste_cell)]));
    
    items.push(group(
        state,
        "编辑",
        pal,
        vec![
            icon_btn(state.ribbon_options, icons::UNDO, t(lang, "撤销").into(), "h-undo".into(), false, can_undo, hover, pal, |s| {
                run_cmd(s, Command::Undo);
            }),
            icon_btn(state.ribbon_options, icons::REDO, t(lang, "重做").into(), "h-redo".into(), false, can_redo, hover, pal, |s| {
                run_cmd(s, Command::Redo);
            }),
        ],
    ));
    
    items.push(group(
        state,
        "查找",
        pal,
        vec![
            icon_btn(state.ribbon_options, icons::SEARCH, t(lang, "查找").into(), "h-find".into(), state.find.open, true, hover, pal, |s| {
                s.toggle_find();
            }),
            icon_btn(state.ribbon_options, icons::REPLACE, t(lang, "替换").into(), "h-replace".into(), false, true, hover, pal, |s| {
                s.find.open = true;
                s.popup = Popup::None;
            }),
        ],
    ));
    
    items.push(group(
        state,
        "字体",
        pal,
        vec![
            icon_btn(state.ribbon_options, icons::BOLD, t(lang, "加粗").into(), "h-bold".into(), fmt.bold, true, hover, pal, |s| {
                run_cmd(s, Command::ToggleBold);
            }),
            icon_btn(state.ribbon_options, icons::ITALIC, t(lang, "斜体").into(), "h-italic".into(), fmt.italic, true, hover, pal, |s| {
                run_cmd(s, Command::ToggleItalic);
            }),
            icon_btn(state.ribbon_options, icons::STRIKE, t(lang, "删除线").into(), "h-strike".into(), fmt.strike, true, hover, pal, |s| {
                run_cmd(s, Command::ToggleStrike);
            }),
            icon_btn(state.ribbon_options, icons::CODE_INLINE, t(lang, "行内代码").into(), "h-code".into(), fmt.code, true, hover, pal, |s| {
                run_cmd(s, Command::ToggleCode);
            }),
            icon_btn(state.ribbon_options, icons::SUPERSCRIPT, t(lang, "上标").into(), "h-sup".into(), fmt.superscript, true, hover, pal, |s| {
                run_cmd(s, Command::ToggleSuperscript);
            }),
            icon_btn(state.ribbon_options, icons::SUBSCRIPT, t(lang, "下标").into(), "h-sub".into(), fmt.subscript, true, hover, pal, |s| {
                run_cmd(s, Command::ToggleSubscript);
            }),
        ],
    ));
    
    let tight = fmt.list == Some(false);
    let ordered = fmt.list == Some(true);
    items.push(group(
        state,
        "段落",
        pal,
        vec![
            icon_btn(state.ribbon_options, icons::BULLET_LIST, t(lang, "项目符号").into(), "h-bullet".into(), tight, true, hover, pal, |s| {
                run_cmd(s, Command::SetBlock(BlockKind::Bullet));
            }),
            icon_btn(state.ribbon_options, icons::ORDERED_LIST, t(lang, "编号").into(), "h-ordered".into(), ordered, true, hover, pal, |s| {
                run_cmd(s, Command::SetBlock(BlockKind::Ordered));
            }),
            icon_btn(state.ribbon_options, icons::INDENT_DECREASE, t(lang, "减少缩进").into(), "h-outdent".into(), false, true, hover, pal, |s| {
                run_cmd(s, Command::Outdent);
            }),
            icon_btn(state.ribbon_options, icons::INDENT_INCREASE, t(lang, "增加缩进").into(), "h-indent".into(), false, true, hover, pal, |s| {
                run_cmd(s, Command::Indent);
            }),
            icon_btn(state.ribbon_options, icons::ALIGN_LEFT, t(lang, "左对齐").into(), "h-align-left".into(), fmt.align == TextAlign::Left, true, hover, pal, |s| {
                run_cmd(s, Command::SetAlign(TextAlign::Left));
            }),
            icon_btn(state.ribbon_options, icons::ALIGN_CENTER, t(lang, "居中").into(), "h-align-center".into(), fmt.align == TextAlign::Center, true, hover, pal, |s| {
                run_cmd(s, Command::SetAlign(TextAlign::Center));
            }),
            icon_btn(state.ribbon_options, icons::ALIGN_RIGHT, t(lang, "右对齐").into(), "h-align-right".into(), fmt.align == TextAlign::Right, true, hover, pal, |s| {
                run_cmd(s, Command::SetAlign(TextAlign::Right));
            }),
            icon_btn(state.ribbon_options, icons::ALIGN_JUSTIFY, t(lang, "两端对齐").into(), "h-align-justify".into(), fmt.align == TextAlign::Justify, true, hover, pal, |s| {
                run_cmd(s, Command::SetAlign(TextAlign::Justify));
            }),
            icon_btn(state.ribbon_options, icons::QUOTE, t(lang, "引用").into(), "h-quote".into(), fmt.quote, true, hover, pal, |s| {
                run_cmd(s, Command::SetBlock(BlockKind::Quote));
            }),
        ],
    ));
    
    // 样式 gallery: 正文 + 标题 1..6. The cards switch to the compact
    // one-row variant as soon as the group is dragged below its standard
    // width; the row's adaptive flow wraps them onto two rows when the
    // width drops below seven compact cards.
    let opts = state.ribbon_options;
    let style_assigned = state.ribbon_group_widths.get("样式").copied();
    let style_compact = opts.compact || opts.two_row || style_assigned.is_some_and(|w| w < 440.0);
    let style_two_row = opts.two_row;
    let style_width_override: Option<f64> = if style_compact && !style_two_row {
        style_assigned.and_then(|w| {
            let avail = w - 1.0 - 16.0 - 4.0 * 6.0;
            let cw = avail / 7.0;
            if (34.0..56.0).contains(&cw) {
                Some(cw)
            } else {
                None
            }
        })
    } else {
        None
    };
    let block = fmt.block;
    let mut styles: Vec<AnyView<State>> = Vec::new();
    styles.push(style_card(
        opts,
        style_compact,
        style_two_row,
        style_width_override,
        t(lang, "正文").to_string(),
        "h-p".into(),
        block == BlockKind::Paragraph,
        0,
        hover,
        pal,
        |s| {
            run_cmd(s, Command::SetBlock(BlockKind::Paragraph));
        },
    ));
    for level in 1..=6u8 {
        let zh: &'static str = match level {
            1 => "标题1",
            2 => "标题2",
            3 => "标题3",
            4 => "标题4",
            5 => "标题5",
            _ => "标题6",
        };
        let label = if lang == Lang::Zh {
            format!("标题 {level}")
        } else {
            t(lang, zh).to_string()
        };
        styles.push(style_card(
            opts,
            style_compact,
            style_two_row,
            style_width_override,
            label,
            format!("h-h{level}"),
            block == BlockKind::Heading(level),
            level,
            hover,
            pal,
            move |s| {
                run_cmd(s, Command::SetBlock(BlockKind::Heading(level)));
            },
        ));
    }
    items.push(group(state, "样式", pal, styles));

    // Group ordering from the right-click menu: 0 default, 1 edit first,
    // 2 styles first. The six Home groups are rebuilt in their display order.
    let perm: &[usize] = match state.ribbon_options.order {
        1 => &[1, 3, 4, 2, 0, 5],
        2 => &[5, 3, 4, 1, 2, 0],
        _ => &[0, 1, 2, 3, 4, 5],
    };
    if items.len() == start + perm.len() {
        let mut old: Vec<Option<AnyView<State>>> = items.drain(start..).map(Some).collect();
        for &idx in perm {
            if let Some(v) = old[idx].take() {
                items.push(v);
            }
        }
    }
}

fn hint_box(state: &State, pal: &Palette, zh: &'static str) -> AnyView<State> {
    let lang = state.lang;
    let pal = *pal;
    any(Padding(
        inset(18.0, 12.0, 12.0, 8.0),
        SizedBox(
            Some(300.0),
            None,
        )
        .child(text(t_sized(lang, zh)).size(11.0).color(pal.muted)),
    ))
}

fn t_sized(lang: Lang, zh: &'static str) -> String {
    match zh {
        "hint-view" => t(
            lang,
            "渲染、源码、对照、阅读均支持缩放。对照模式将鼠标移到某一栏后，可用 Ctrl+滚轮单独缩放该栏。",
        )
        .to_string(),
        "hint-insert" => t(
            lang,
            "Mermaid 支持流程、时序、甘特等图；公式支持行内 $…$ 与公式块 $$…$$，也可从插入页签插入。",
        )
        .to_string(),
        "hint-home" => t(
            lang,
            "Markdown 优先，Word 式操作；支持 Mermaid、公式、上下标与多格式导出。作者信息见关于小文。",
        )
        .to_string(),
        _ => String::new(),
    }
}

// -- Insert -----------------------------------------------------------------

fn insert_tab(state: &State, pal: &Palette, items: &mut Vec<AnyView<State>>) {
    let hover = &state.hover;
    let lang = state.lang;
    let p = *pal;

    // 表格 button with an 8 × 10 picker popup.
    let grid_open = state.popup == Popup::TableGrid;
    let table_btn = icon_btn(
        state.ribbon_options,
        icons::TABLE,
        t(lang, "表格").into(),
        "i-table".into(),
        grid_open,
        true,
        hover,
        pal,
        |s: &mut State| {
            s.popup = if s.popup == Popup::TableGrid {
                Popup::None
            } else {
                Popup::TableGrid
            };
        },
    );
    let grid_menu: Option<AnyView<State>> = if grid_open {
        let mut grid_rows: Vec<AnyView<State>> = Vec::new();
        let pick = state.grid_pick;
        for r in 0..10usize {
            let mut cells: Vec<AnyView<State>> = Vec::new();
            for c in 0..8usize {
                let lit = r < pick.0 && c < pick.1;
                let cell = SizedBox(Some(15.0), Some(15.0)).child(
                    container(colored_box::<State>().fill(if lit { p.accent_weak } else { p.panel }).expand())
                        .radius(2.0)
                        .border(if lit { p.accent } else { p.border }, 1.0),
                );
                let hit = GestureDetector(
                    mouse_region(any(cell))
                        .cursor(CursorIcon::Pointer)
                        .on_enter(move |s: &mut State| {
                            s.grid_pick = (r + 1, c + 1);
                        }),
                )
                .on_tap(move |s: &mut State| {
                    s.popup = Popup::None;
                    s.doc_mut()
                        .editor
                        .execute(Command::InsertTable { rows: r + 1, columns: c + 1 });
                });
                cells.push(any(hit));
            }
            grid_rows.push(any(row().gap(2.0).children(cells)));
        }
        let label = format!(
            "{} {} × {}",
            t(lang, "插入"),
            pick.0.max(1),
            pick.1.max(1)
        );
        let content = column()
            .cross_axis(CrossAxisAlignment::Center)
            .gap(5.0)
            .child(any(row_views_list(grid_rows)))
            .child(any(text(label).size(11.5).color(p.text)));
        Some(any(
            container(Padding(inset(8.0, 8.0, 8.0, 8.0), content))
                .fill(p.panel)
                .radius(6.0)
                .border(p.border, 1.0),
        ))
    } else {
        None
    };
    let table_portal = overlay_portal(table_btn)
        .overlay(grid_menu)
        .placement(OverlayPlacement::on(OverlaySide::Bottom))
        .on_outside_tap(|s: &mut State| {
            if s.popup == Popup::TableGrid {
                s.popup = Popup::None;
            }
        })
        .on_escape(|s: &mut State| s.popup = Popup::None);

    let buttons = vec![
        any(table_portal),
        icon_btn(state.ribbon_options, icons::LINK, t(lang, "链接").into(), "i-link".into(), false, true, hover, pal, |s| {
            s.open_insert(Dialog::InsertLink);
        }),
        icon_btn(state.ribbon_options, icons::IMAGE, t(lang, "图片").into(), "i-image".into(), false, true, hover, pal, |s| {
            s.open_insert(Dialog::InsertImage);
        }),
        icon_btn(state.ribbon_options, icons::MERMAID, "Mermaid".into(), "i-mermaid".into(), false, true, hover, pal, |s| {
            s.open_insert(Dialog::InsertMermaid);
        }),
        icon_btn(state.ribbon_options, icons::SIGMA, t(lang, "公式").into(), "i-formula".into(), false, true, hover, pal, |s| {
            s.open_insert(Dialog::InsertFormula);
        }),
        icon_btn(state.ribbon_options, icons::CODE_BLOCK, t(lang, "代码块").into(), "i-code".into(), false, true, hover, pal, |s| {
            run_cmd(s, Command::SetBlock(BlockKind::Code));
        }),
        icon_btn(state.ribbon_options, icons::MINUS, t(lang, "分割线").into(), "i-rule".into(), false, true, hover, pal, |s| {
            run_cmd(s, Command::InsertRule);
        }),
    ];
    items.push(group(state, "插入", pal, buttons));
    items.push(hint_box(state, pal, "hint-insert"));
}

/// `column().child()` only takes one view per call; append rows one by one.
fn row_views_list(rows: Vec<AnyView<State>>) -> AnyView<State> {
    let mut col = column().gap(2.0);
    for r in rows {
        col = col.child(any(r));
    }
    any(col)
}

// -- View -------------------------------------------------------------------

fn view_tab(state: &State, pal: &Palette, items: &mut Vec<AnyView<State>>) {
    let hover = &state.hover;
    let lang = state.lang;
    let mode = state.view_mode;
    let zoom = (state.active_zoom() * 100.0).round() as i32;
    let compare = mode == DocMode::Compare;
    let split_vis = state.split_visible();

    items.push(group(
        state,
        "模式",
        pal,
        vec![
            icon_btn(state.ribbon_options, icons::FILE_TEXT, t(lang, "渲染").into(), "v-render".into(), mode == DocMode::Render, true, hover, pal, |s| {
                s.set_doc_mode(DocMode::Render);
            }),
            icon_btn(state.ribbon_options, icons::FILE_CODE, t(lang, "源码").into(), "v-source".into(), mode == DocMode::Source, true, hover, pal, |s| {
                s.set_doc_mode(DocMode::Source);
            }),
            icon_btn(state.ribbon_options, icons::COLUMNS, t(lang, "对照").into(), "v-compare".into(), mode == DocMode::Compare, true, hover, pal, |s| {
                s.set_doc_mode(DocMode::Compare);
            }),
            icon_btn(state.ribbon_options, icons::EYE, t(lang, "阅读").into(), "v-reading".into(), mode == DocMode::Reading, true, hover, pal, |s| {
                s.set_doc_mode(DocMode::Reading);
            }),
        ],
    ));
    
    items.push(group(
        state,
        "页面",
        pal,
        vec![
            icon_btn(state.ribbon_options, icons::ROWS, t(lang, "分页").into(), "v-pages".into(), state.paginated, true, hover, pal, |s| {
                s.toggle_paginated();
            }),
            icon_btn(state.ribbon_options, icons::SETTINGS2, t(lang, "页面设置").into(), "v-pagesetup".into(), false, true, hover, pal, |s| {
                s.open_insert(Dialog::PageSetup);
            }),
        ],
    ));
    
    // 分屏 (0.47): 分屏 / 垂直 / 水平 / 同步 / 差异
    let split_active = compare || state.split_open;
    let can_diff = compare || state.selected_tab_pair().is_some();
    items.push(group(
        state,
        "分屏",
        pal,
        vec![
            icon_btn(
                state.ribbon_options,
                icons::PANEL_RIGHT,
                t(lang, "分屏").into(),
                "v-split".into(),
                split_active,
                !compare,
                hover,
                pal,
                |s| s.toggle_split(),
            ),
            icon_btn(
                state.ribbon_options,
                icons::COLUMNS,
                t(lang, "垂直").into(),
                "v-split-v".into(),
                state.split_axis == SplitAxis::Vertical && split_vis,
                true,
                hover,
                pal,
                |s| s.choose_split_axis(SplitAxis::Vertical),
            ),
            icon_btn(
                state.ribbon_options,
                icons::ROWS,
                t(lang, "水平").into(),
                "v-split-h".into(),
                state.split_axis == SplitAxis::Horizontal && split_vis,
                true,
                hover,
                pal,
                |s| s.choose_split_axis(SplitAxis::Horizontal),
            ),
            icon_btn(
                state.ribbon_options,
                icons::REFRESH_CW,
                t(lang, "同步").into(),
                "v-sync".into(),
                state.sync_scroll && compare,
                compare,
                hover,
                pal,
                |s| s.toggle_sync_scroll(),
            ),
            icon_btn(
                state.ribbon_options,
                icons::DIFF,
                t(lang, "差异").into(),
                "v-diff".into(),
                state.diff_mode && compare,
                can_diff,
                hover,
                pal,
                |s| s.diff_button(),
            ),
        ],
    ));
    
    items.push(group(
        state,
        "显示",
        pal,
        vec![
            icon_btn(state.ribbon_options, icons::SUN, t(lang, "浅色").into(), "v-light".into(), state.appearance == Appearance::Light, true, hover, pal, |s| {
                s.set_appearance(Appearance::Light);
            }),
            icon_btn(state.ribbon_options, icons::MOON, t(lang, "深色").into(), "v-dark".into(), state.appearance == Appearance::Dark, true, hover, pal, |s| {
                s.set_appearance(Appearance::Dark);
            }),
            icon_btn(state.ribbon_options, icons::EYE_CARE, t(lang, "护眼").into(), "v-eye".into(), state.appearance == Appearance::Eye, true, hover, pal, |s| {
                s.set_appearance(Appearance::Eye);
            }),
            icon_btn(state.ribbon_options, icons::MONITOR, t(lang, "跟随系统").into(), "v-system".into(), state.appearance == Appearance::System, true, hover, pal, |s| {
                s.set_appearance(Appearance::System);
            }),
        ],
    ));
    
    items.push(group(
        state,
        "输出",
        pal,
        vec![
            icon_btn(state.ribbon_options, icons::DOWNLOAD, t(lang, "导出").into(), "v-export".into(), false, true, hover, pal, |s| {
                s.open_insert(Dialog::Export);
            }),
            icon_btn(state.ribbon_options, icons::FILE_TEXT, t(lang, "打印预览").into(), "v-preview".into(), false, true, hover, pal, |s| {
                s.open_print_preview();
            }),
            icon_btn(state.ribbon_options, icons::PRINTER, t(lang, "打印").into(), "v-print".into(), false, true, hover, pal, |s| {
                s.print_doc();
            }),
        ],
    ));
    
    let zoom_label = format!("{zoom}%");
    items.push(group(
        state,
        "缩放",
        pal,
        vec![
            icon_btn(state.ribbon_options, icons::ZOOM_OUT, t(lang, "缩小").into(), "v-zoomout".into(), false, zoom > 50, hover, pal, |s| {
                s.zoom_by(-5.0);
            }),
            any(
                SizedBox(Some(44.0), Some(52.0)).child(
                    Align(
                        Alignment::CENTER,
                        text(zoom_label).size(12.0).color(pal.text).weight(FontWeight::LIGHT),
                    ),
                ),
            ),
            icon_btn(state.ribbon_options, icons::ZOOM_IN, t(lang, "放大").into(), "v-zoomin".into(), false, zoom < 250, hover, pal, |s| {
                s.zoom_by(5.0);
            }),
        ],
    ));
    items.push(hint_box(state, pal, "hint-view"));
}

// -- Table tools (contextual) ----------------------------------------------

fn table_tab(state: &State, pal: &Palette, items: &mut Vec<AnyView<State>>) {
    let hover = &state.hover;
    let lang = state.lang;
    let align = state.doc().editor.formatting().column_align;

    items.push(group(
        state,
        "行",
        pal,
        vec![
            icon_btn(state.ribbon_options, icons::ARROW_UP_TO_LINE, t(lang, "上方插入行").into(), "t-above".into(), false, true, hover, pal, |s| {
                run_cmd(s, Command::InsertRow { below: false });
            }),
            icon_btn(state.ribbon_options, icons::ARROW_DOWN_TO_LINE, t(lang, "下方插入行").into(), "t-below".into(), false, true, hover, pal, |s| {
                run_cmd(s, Command::InsertRow { below: true });
            }),
            icon_btn(state.ribbon_options, icons::TRASH, t(lang, "删除当前行").into(), "t-delrow".into(), false, true, hover, pal, |s| {
                run_cmd(s, Command::DeleteRow);
            }),
        ],
    ));
    
    items.push(group(
        state,
        "列",
        pal,
        vec![
            icon_btn(state.ribbon_options, icons::ARROW_LEFT_TO_LINE, t(lang, "左侧插入列").into(), "t-left".into(), false, true, hover, pal, |s| {
                run_cmd(s, Command::InsertColumn { right: false });
            }),
            icon_btn(state.ribbon_options, icons::ARROW_RIGHT_TO_LINE, t(lang, "右侧插入列").into(), "t-right".into(), false, true, hover, pal, |s| {
                run_cmd(s, Command::InsertColumn { right: true });
            }),
            icon_btn(state.ribbon_options, icons::TRASH, t(lang, "删除当前列").into(), "t-delcol".into(), false, true, hover, pal, |s| {
                run_cmd(s, Command::DeleteColumn);
            }),
        ],
    ));
    
    items.push(group(
        state,
        "对齐",
        pal,
        vec![
            icon_btn(state.ribbon_options, icons::ALIGN_LEFT, t(lang, "列左对齐").into(), "t-align-l".into(), align == Some(ColumnAlign::Left), true, hover, pal, |s| {
                run_cmd(s, Command::SetColumnAlign(ColumnAlign::Left));
            }),
            icon_btn(state.ribbon_options, icons::ALIGN_CENTER, t(lang, "列居中").into(), "t-align-c".into(), align == Some(ColumnAlign::Center), true, hover, pal, |s| {
                run_cmd(s, Command::SetColumnAlign(ColumnAlign::Center));
            }),
            icon_btn(state.ribbon_options, icons::ALIGN_RIGHT, t(lang, "列右对齐").into(), "t-align-r".into(), align == Some(ColumnAlign::Right), true, hover, pal, |s| {
                run_cmd(s, Command::SetColumnAlign(ColumnAlign::Right));
            }),
        ],
    ));
    
    items.push(group(
        state,
        "表格",
        pal,
        vec![icon_btn(state.ribbon_options, icons::TRASH, t(lang, "删除表格").into(), "t-deltable".into(), false, true, hover, pal, |s| {
            run_cmd(s, Command::DeleteTable);
        })],
    ));
}

// -- Help -------------------------------------------------------------------

fn help_tab(state: &State, pal: &Palette, items: &mut Vec<AnyView<State>>) {
    let hover = &state.hover;
    let lang = state.lang;
    items.push(group(
        state,
        "帮助",
        pal,
        vec![
            icon_btn(state.ribbon_options, icons::BOOK_OPEN, t(lang, "快捷键").into(), "hp-keys".into(), false, true, hover, pal, |s| {
                s.dialog = Some(Dialog::Shortcuts);
            }),
            icon_btn(state.ribbon_options, icons::INFO, t(lang, "关于小文").into(), "hp-about".into(), false, true, hover, pal, |s| {
                s.dialog = Some(Dialog::About);
            }),
        ],
    ));
        let about_icon: AnyView<State> = match &state.app_icon {
        Some(src) => any(SizedBox(Some(38.0), Some(38.0)).child(frust::Image(src.clone()))),
        None => any(SizedBox(Some(38.0), Some(38.0))),
    };
    let about_inline = Padding(
        inset(5.0, 0.0, 5.0, 0.0),
        row()
            .cross_axis(CrossAxisAlignment::Center)
            .gap(9.0)
            .child(about_icon)
            .child(any(
                column()
                    .gap(2.0)
                    .child(any(
                        text("小文 Doc Lite".to_string())
                            .size(12.0)
                            .color(pal.text)
                            .weight(FontWeight::SEMI_BOLD),
                    ))
                    .child(any(
                        text(format!("v{APP_VERSION} · {}", t(lang, "多文件版")))
                            .size(11.0)
                            .color(pal.muted),
                    )),
            )),
    );
    items.push(group(
        state,
        "版本",
        pal,
        vec![any(
            SizedBox(Some(190.0), Some(54.0)).child(Align(
                Alignment::new(-1.0, 0.0),
                about_inline,
            )),
        )],
    ));
}

// ---------------------------------------------------------------------------
// Workspace (single / split / compare panes)
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq)]
enum PaneKind {
    Primary,
    Mirror,
    Split,
}

fn pane_editor(doc: &crate::model::Doc, kind: PaneKind) -> &frust_markdown_editor::EditorState {
    match kind {
        PaneKind::Primary => &doc.editor,
        PaneKind::Mirror => doc.mirror.as_ref().unwrap_or(&doc.editor),
        PaneKind::Split => doc.split.as_ref().unwrap_or(&doc.editor),
    }
}

fn workspace(state: &mut State, pal: &Palette) -> AnyView<State> {
    let mode = state.view_mode;
    let dark = state.appearance.is_dark();
    let p = *pal;
    let lang = state.lang;
    match mode {
        DocMode::Compare => {
            let ai = state.active_index();
            let left_md = state.docs[ai].editor.markdown();
            let ti = state.compare_target_index();
            let right_md = state.docs[ti].markdown();
            let diff = if state.diff_mode {
                Some(crate::diff::compute(&left_md, &right_md))
            } else {
                None
            };
            let changes = diff.as_ref().map(|d| d.changes);

            // Left pane head: 左侧文档 + document picker + counts + zoom
            let lines = left_md.lines().count().max(1);
            let chars = left_md.chars().count();
            let meta = if lang.is_en() {
                format!("{lines} lines · {chars} chars")
            } else {
                format!("{lines} 行 · {chars} 字符")
            };
            let left_zoom = (state.compare_source_zoom * 100.0).round() as i32;
            let left_head = pane_head(
                icons::FILE_CODE,
                t(lang, "左侧文档").to_string(),
                vec![
                    doc_select(state, true, pal),
                    meta_label(meta, p.muted, pal),
                    pane_zoom(
                        left_zoom,
                        "cz-left",
                        &state.hover,
                        pal,
                        1.0,
                        |s| s.zoom_by_side(-10.0, CompareSide::Source),
                        |s| s.zoom_by_side(10.0, CompareSide::Source),
                    ),
                ],
                pal,
            );
            // Right pane head: 右侧文档 + target picker + 差异/同步 + count + zoom
            let right_zoom = (state.compare_render_zoom * 100.0).round() as i32;
            let mut right_tools = vec![doc_select(state, false, pal)];
            right_tools.push(compare_toggle(
                icons::DIFF,
                t(lang, "差异").to_string(),
                "ct-diff".into(),
                state.diff_mode,
                &state.hover,
                pal,
                |s| s.toggle_diff_mode(),
            ));
            right_tools.push(compare_toggle(
                if state.sync_scroll { icons::LINK2 } else { icons::UNLINK },
                t(lang, "同步").to_string(),
                "ct-sync".into(),
                state.sync_scroll,
                &state.hover,
                pal,
                |s| s.toggle_sync_scroll(),
            ));
            if let Some(n) = changes {
                let label = if n == 0 {
                    t(lang, "无差异").to_string()
                } else if lang.is_en() {
                    format!("{n} changes")
                } else {
                    format!("{n} 处差异")
                };
                let color = if n > 0 { p.accent } else { p.muted };
                right_tools.push(meta_label(label, color, pal));
            }
            right_tools.push(pane_zoom(
                right_zoom,
                "cz-right",
                &state.hover,
                pal,
                1.0,
                |s| s.zoom_by_side(-10.0, CompareSide::Render),
                |s| s.zoom_by_side(10.0, CompareSide::Render),
            ));
            let right_head = pane_head(
                icons::FILE_TEXT,
                t(lang, "右侧文档").to_string(),
                right_tools,
                pal,
            );
            let ratio = state.compare_split.clamp(MIN_SPLIT, MAX_SPLIT);
            let lf = ratio.round() as u32;
            let rf = 100u32.saturating_sub(lf);

            if let Some(d) = diff.as_ref() {
                // Diff mode renders aligned left/right pairs in one shared
                // scroll view: both sides always keep the same row heights and
                // vertical positions, and additions/deletions get a neutral
                // placeholder on the opposite side.
                let body = diff_pairs_view(state, pal, d.pairs.clone(), dark);
                if state.split_axis == SplitAxis::Vertical {
                    let header = SizedBox(None, Some(36.0)).child(
                        row()
                            .cross_axis(CrossAxisAlignment::Stretch)
                            .flex(lf, container(left_head).fill(p.panel))
                            .child(any(split_divider(state, pal)))
                            .flex(rf, container(right_head).fill(p.panel)),
                    );
                    return any(column()
                        .cross_axis(CrossAxisAlignment::Stretch)
                        .child(any(header))
                        .flex(1, container(body).fill(p.editor_bg)));
                } else {
                    let header = column()
                        .cross_axis(CrossAxisAlignment::Stretch)
                        .child(any(container(left_head).fill(p.panel)))
                        .child(any(split_divider(state, pal)))
                        .child(any(container(right_head).fill(p.panel)));
                    return any(column()
                        .cross_axis(CrossAxisAlignment::Stretch)
                        .child(any(header))
                        .flex(1, container(body).fill(p.editor_bg)));
                }
            }

            let left_body = pane_view(state, pal, PaneKind::Primary);
            let right_body = pane_view(state, pal, PaneKind::Mirror);

            let left_section = column()
                .cross_axis(CrossAxisAlignment::Stretch)
                .child(any(left_head))
                .flex(1, container(left_body).fill(p.editor_bg));
            let right_section = column()
                .cross_axis(CrossAxisAlignment::Stretch)
                .child(any(right_head))
                .flex(1, container(right_body).fill(p.editor_bg));

            if state.split_axis == SplitAxis::Vertical {
                any(row()
                    .cross_axis(CrossAxisAlignment::Stretch)
                    .flex(lf, left_section)
                    .child(any(split_divider(state, pal)))
                    .flex(rf, right_section))
            } else {
                any(column()
                    .cross_axis(CrossAxisAlignment::Stretch)
                    .flex(lf, left_section)
                    .child(any(split_divider(state, pal)))
                    .flex(rf, right_section))
            }
        }
        _ => {
            if !state.split_open {
                return any(container(pane_view(state, pal, PaneKind::Primary)).fill(p.editor_bg));
            }
            let ai = state.active_index();
            let doc = &state.docs[ai];
            let doc_title = doc.title(lang);
            let zoom_pct = (doc.zoom * 100.0).round() as i32;
            let (left_head, right_head): (AnyView<State>, AnyView<State>) = match mode {
                DocMode::Render => (
                    pane_head(icons::FILE_TEXT, doc_title, vec![], pal),
                    pane_head(icons::FILE_TEXT, t(lang, "当前文档").to_string(), vec![], pal),
                ),
                DocMode::Reading => (
                    pane_head(icons::EYE, doc_title, vec![], pal),
                    pane_head(icons::EYE, t(lang, "阅读预览").to_string(), vec![], pal),
                ),
                _ => {
                    let src = doc.editor.markdown();
                    let lines = src.lines().count().max(1);
                    let chars = src.chars().count();
                    let meta = if lang.is_en() {
                        format!("{lines} lines · {chars} chars")
                    } else {
                        format!("{lines} 行 · {chars} 字符")
                    };
                    (
                        pane_head(
                            icons::FILE_CODE,
                            t(lang, "Markdown源码").to_string(),
                            vec![
                                meta_label(meta, p.muted, pal),
                                pane_zoom(
                                    zoom_pct,
                                    "sz-src",
                                    &state.hover,
                                    pal,
                                    0.0,
                                    |s| s.zoom_by(-10.0),
                                    |s| s.zoom_by(10.0),
                                ),
                            ],
                            pal,
                        ),
                        pane_head(
                            icons::FILE_CODE,
                            t(lang, "Markdown源码").to_string(),
                            vec![],
                            pal,
                        ),
                    )
                }
            };
            let left_pane = column()
                .cross_axis(CrossAxisAlignment::Stretch)
                .child(any(left_head))
                .flex(1, container(pane_view(state, pal, PaneKind::Primary)).fill(p.editor_bg));
            let right_pane = column()
                .cross_axis(CrossAxisAlignment::Stretch)
                .child(any(right_head))
                .flex(1, container(pane_view(state, pal, PaneKind::Split)).fill(p.editor_bg));
            let ratio = state.split_ratio.clamp(MIN_SPLIT, MAX_SPLIT);
            let lf = ratio.round() as u32;
            let rf = 100u32.saturating_sub(lf);
            if state.split_axis == SplitAxis::Vertical {
                any(row()
                    .cross_axis(CrossAxisAlignment::Stretch)
                    .flex(lf, left_pane)
                    .child(any(split_divider(state, pal)))
                    .flex(rf, right_pane))
            } else {
                any(column()
                    .cross_axis(CrossAxisAlignment::Stretch)
                    .flex(lf, left_pane)
                    .child(any(split_divider(state, pal)))
                    .flex(rf, right_pane))
            }
        }
    }
}

/// 36 px pane header: icon + 600-weight title at the left, tools at the right,
/// 1 px bottom border over the panel colour (0.47 `.pane-head`).
fn pane_head(
    icon: StrokedIconSource,
    title: String,
    tools: Vec<AnyView<State>>,
    pal: &Palette,
) -> AnyView<State> {
    let mut inner = row()
        .cross_axis(CrossAxisAlignment::Center)
        .gap(6.0)
        .child(any(frust::icon(icon).size(14.0).stroke_width(2.0).color(pal.text)))
        .child(any(
            text(title)
                .size(11.5)
                .color(pal.text)
                .weight(FontWeight::SEMI_BOLD),
        ))
        .flex(1, filler(clear()));
    for tool in tools {
        inner = inner.child(any(tool));
    }
    let body = SizedBox(None, Some(35.0)).child(Padding(
        inset(14.0, 0.0, 14.0, 0.0),
        Align(Alignment::new(-1.0, 0.0), inner),
    ));
    any(
        column()
            .cross_axis(CrossAxisAlignment::Stretch)
            .child(any(container(body).fill(pal.panel)))
            .child(any(SizedBox(None, Some(1.0)).child(
                colored_box::<State>().fill(pal.border).expand(),
            ))),
    )
}

fn meta_label(label: String, color: Color, _pal: &Palette) -> AnyView<State> {
    any(text(label).size(11.0).color(color))
}

/// `− 100% ＋` pane zoom control (0.47 `.pane-zoom`). `glyph_lift` raises the
/// −/+ glyphs by that many logical pixels (1.0 in compare view).
fn pane_zoom(
    percent: i32,
    key_prefix: &str,
    hover: &Option<String>,
    pal: &Palette,
    glyph_lift: f64,
    on_minus: impl Fn(&mut State) + 'static,
    on_plus: impl Fn(&mut State) + 'static,
) -> AnyView<State> {
    let p = *pal;
    let minus_key = format!("{key_prefix}-minus");
    let plus_key = format!("{key_prefix}-plus");
    let minus = pane_zoom_btn("−", minus_key, hover, pal, glyph_lift, on_minus);
    let plus = pane_zoom_btn("＋", plus_key, hover, pal, glyph_lift, on_plus);
    any(row()
        .cross_axis(CrossAxisAlignment::Center)
        .gap(4.0)
        .child(any(minus))
        .child(any(
            SizedBox(Some(38.0), None).child(
                Align(
                    Alignment::CENTER,
                    text(format!("{percent}%"))
                        .size(11.5)
                        .color(p.muted),
                ),
            ),
        ))
        .child(any(plus)))
}

fn pane_zoom_btn(
    glyph: &'static str,
    key: String,
    hover: &Option<String>,
    pal: &Palette,
    glyph_lift: f64,
    on_press: impl Fn(&mut State) + 'static,
) -> AnyView<State> {
    let p = *pal;
    let hov = is_hover(hover, &key);
    let bg = if hov { p.hover } else { p.panel };
    // Under centered Align, bottom padding of 2*lift raises the glyph by lift
    // logical pixels without changing the 20×20 button box.
    let glyph = Padding(
        inset(0.0, 0.0, 0.0, glyph_lift * 2.0),
        text(glyph.to_string()).size(12.0).color(p.text),
    );
    let body = SizedBox(Some(20.0), Some(20.0)).child(
        container(
            GestureDetector(Align(Alignment::CENTER, glyph))
            .on_tap(on_press),
        )
        .fill(bg)
        .radius(3.0)
        .border(p.border, 1.0),
    );
    hover_wrap(any(body), key)
}

/// 0.47 `.compare-toggle`: icon + label pill button, 24 px tall.
fn compare_toggle(
    icon: StrokedIconSource,
    label: String,
    key: String,
    active: bool,
    hover: &Option<String>,
    pal: &Palette,
    on_press: impl Fn(&mut State) + 'static,
) -> AnyView<State> {
    let p = *pal;
    let hov = is_hover(hover, &key);
    let (bg, border, fg) = if active {
        (p.accent_weak, p.accent, p.accent)
    } else if hov {
        (p.hover, p.border, p.text)
    } else {
        (p.panel, p.border, p.muted)
    };
    let body = SizedBox(Some(54.0), Some(24.0)).child(
        container(
            GestureDetector(
                Align(
                    // Optically centre the glyph ink: the text line box sits a
                    // little high inside the 24 px pill, so nudge it up from
                    // geometric centre. The extra 8/3 px top pad then lowers the
                    // label lockup by exactly 2 px (this alignment translates
                    // only ¾ of extra top padding into content shift).
                    Alignment::new(0.0, -0.5),
                    Padding(
                        inset(7.0, 8.0 / 3.0, 7.0, 0.0),
                        row()
                            .cross_axis(CrossAxisAlignment::Center)
                            .gap(4.0)
                            .child(any(frust::icon(icon).size(13.0).stroke_width(2.0).color(fg)))
                            .child(any(text(label).size(11.0).color(fg))),
                    ),
                ),
            )
            .on_tap(on_press),
        )
        .fill(bg)
        .radius(4.0)
        .border(border, 1.0),
    );
    hover_wrap(any(body), key)
}

/// Compare document picker (0.47 `<select class="compare-doc-select">`).
fn doc_select(state: &State, left: bool, pal: &Palette) -> AnyView<State> {
    let lang = state.lang;
    let p = *pal;
    let popup = if left {
        Popup::CompareLeftDoc
    } else {
        Popup::CompareRightDoc
    };
    let open = state.popup == popup;
    let active_i = state.active_index();
    let label = if left {
        state.docs[active_i].title(lang)
    } else {
        match state.compare_target {
            Some(id) => state
                .docs
                .iter()
                .find(|d| d.id == id)
                .map(|d| d.title(lang))
                .unwrap_or_else(|| t(lang, "跟随当前文档").to_string()),
            None => t(lang, "跟随当前文档").to_string(),
        }
    };
    let width = if left { 150.0 } else { 160.0 };
    let pbtn = popup.clone();
    let btn = container(
        GestureDetector(
            SizedBox(Some(width), Some(24.0)).child(Padding(
                inset(6.0, 0.0, 6.0, 0.0),
                row()
                    .cross_axis(CrossAxisAlignment::Center)
                    .gap(4.0)
                    .child(any(text(label).size(11.0).color(p.text)))
                    .flex(1, filler(clear()))
                    .child(any(
                        frust::icon(icons::CHEVRON_DOWN).size(12.0).stroke_width(2.0).color(p.muted),
                    )),
            )),
        )
        .on_tap(move |s: &mut State| {
            s.popup = if s.popup == pbtn {
                Popup::None
            } else {
                pbtn.clone()
            };
        }),
    )
    .fill(p.panel)
    .radius(4.0)
    .border(p.border, 1.0);

    let menu: Option<AnyView<State>> = if open {
        let hover = &state.hover;
        let mut rows: Vec<AnyView<State>> = Vec::new();
        if !left {
            rows.push(doc_pick_item(
                t(lang, "跟随当前文档").to_string(),
                "cd-follow".into(),
                state.compare_target.is_none(),
                hover,
                pal,
                |s| s.set_compare_target(None),
            ));
        }
        for (i, d) in state.docs.iter().enumerate() {
            let id = d.id;
            let title = d.title(lang);
            let selected = if left {
                i == active_i
            } else {
                state.compare_target == Some(id)
            };
            let key = format!("cd-{}-{id}", if left { "l" } else { "r" });
            rows.push(doc_pick_item(title, key, selected, hover, pal, move |s| {
                if left {
                    s.activate(i);
                } else {
                    s.set_compare_target(Some(id));
                }
            }));
        }
        Some(menu_panel(rows, pal, 200.0))
    } else {
        None
    };
    let pout = popup;
    let portal = overlay_portal(btn)
        .overlay(menu)
        .placement(OverlayPlacement::on(OverlaySide::Bottom))
        .on_outside_tap(move |s: &mut State| {
            if s.popup == pout {
                s.popup = Popup::None;
            }
        })
        .on_escape(|s: &mut State| s.popup = Popup::None);
    hover_wrap(
        any(portal),
        if left { "cd-left".into() } else { "cd-right".into() },
    )
}

fn doc_pick_item(
    label: String,
    key: String,
    selected: bool,
    hover: &Option<String>,
    pal: &Palette,
    on_press: impl Fn(&mut State) + 'static,
) -> AnyView<State> {
    let p = *pal;
    let hov = is_hover(hover, &key);
    let bg = if hov { p.hover } else { p.panel };
    let fg = if selected { p.accent } else { p.text };
    let mut content = row()
        .cross_axis(CrossAxisAlignment::Center)
        .gap(6.0)
        .child(any(text(label).size(12.0).color(fg)))
        .flex(1, filler(clear()));
    if selected {
        content = content.child(any(frust::icon(icons::CHECK).size(12.0).stroke_width(2.0).color(p.accent)));
    }
    let view = SizedBox(Some(192.0), Some(28.0)).child(
        GestureDetector(
            container(Padding(inset(8.0, 0.0, 8.0, 0.0), Align(Alignment::new(-1.0, 0.0), content)))
                .fill(bg)
                .radius(4.0),
        )
        .on_tap(move |s: &mut State| {
            s.popup = Popup::None;
            on_press(s);
        }),
    );
    hover_wrap(any(view), key)
}

/// 6 px draggable divider between the panes (drag 28–72 %, double-click reset).
fn split_divider(state: &State, pal: &Palette) -> AnyView<State> {
    let p = *pal;
    let vertical = state.split_axis == SplitAxis::Vertical;
    let active = state.divider_active;
    let hovered = is_hover(&state.hover, "split-divider");
    let color = if active || hovered { p.accent } else { p.border };
    let bar = if vertical {
        any(SizedBox(Some(6.0), None).child(colored_box::<State>().fill(color).expand()))
    } else {
        any(SizedBox(None, Some(6.0)).child(colored_box::<State>().fill(color).expand()))
    };
    let cursor = if vertical {
        CursorIcon::ColResize
    } else {
        CursorIcon::RowResize
    };
    let gesture = GestureDetector(bar)
        .on_pan_start(move |s: &mut State, _d| {
            s.divider_active = true;
        })
        .on_pan_update(move |s: &mut State, d: frust::DragUpdateDetails| {
            let delta = if vertical {
                d.delta.x as f32
            } else {
                d.delta.y as f32
            };
            if delta == 0.0 {
                return;
            }
            let total = if vertical {
                crate::win::client_logical_size()
                    .map(|(w, _)| w)
                    .unwrap_or(1000.0)
            } else {
                let h = crate::win::client_logical_size()
                    .map(|(_, h)| h)
                    .unwrap_or(720.0);
                let chrome = 39.0 + 84.0 + 26.0 + if s.find.open { 41.0 } else { 0.0 };
                (h - chrome).max(120.0)
            };
            let next = s.split_ratio() + delta / total.max(1.0) * 100.0;
            s.set_split_ratio(next);
        })
        .on_pan_end(move |s: &mut State, _d| {
            s.divider_active = false;
        })
        .on_double_tap(|s: &mut State, _d| {
            s.reset_split_ratio();
        });
    let region = mouse_region(gesture)
        .cursor(cursor)
        .on_enter(|s: &mut State| {
            if s.hover.as_deref() != Some("split-divider") {
                s.hover = Some("split-divider".into());
            }
        })
        .on_exit(|s: &mut State| {
            if s.hover.as_deref() == Some("split-divider") {
                s.hover = None;
            }
        });
    any(region)
}

#[derive(Clone, Copy, PartialEq)]
struct DiffCellStyle {
    bg: Color,
    bar: Option<Color>,
    placeholder: bool,
}

/// One aligned diff pair row: left and right cells share a single row height
/// (the taller side wins), additions/deletions get a neutral placeholder on
/// the empty side, and the split gap is drawn like the pane divider. Rendering
/// both sides inside one widget keeps every block vertically aligned even
/// though the two columns have different widths and text wrapping.
struct DiffPairRow<State: 'static> {
    left: AnyView<State>,
    right: AnyView<State>,
    left_style: DiffCellStyle,
    right_style: DiffCellStyle,
    stacked: bool,
    ratio: f64,
    divider: Color,
}

struct DiffPairRowWidget {
    left: frust::authoring::ChildPod,
    right: frust::authoring::ChildPod,
    left_style: DiffCellStyle,
    right_style: DiffCellStyle,
    stacked: bool,
    ratio: f64,
    divider: Color,
    left_rect: frust::kurbo::Rect,
    right_rect: frust::kurbo::Rect,
    width: f64,
    total_h: f64,
}

const DIFF_GAP: f64 = 6.0;

impl<State: 'static> frust::View<State> for DiffPairRow<State> {
    type Element = DiffPairRowWidget;

    fn build(&self, ctx: &mut frust::authoring::BuildCtx<'_>) -> DiffPairRowWidget {
        DiffPairRowWidget {
            left: frust::authoring::build_child(&self.left, ctx),
            right: frust::authoring::build_child(&self.right, ctx),
            left_style: self.left_style,
            right_style: self.right_style,
            stacked: self.stacked,
            ratio: self.ratio,
            divider: self.divider,
            left_rect: frust::kurbo::Rect::ZERO,
            right_rect: frust::kurbo::Rect::ZERO,
            width: 0.0,
            total_h: 0.0,
        }
    }

    fn rebuild(
        &self,
        prev: &Self,
        element: &mut DiffPairRowWidget,
        ctx: &mut frust::authoring::BuildCtx<'_>,
    ) -> frust::authoring::ChangeFlags {
        let mut flags = frust::authoring::ChangeFlags::NONE;
        if prev.left_style != self.left_style || prev.right_style != self.right_style {
            element.left_style = self.left_style;
            element.right_style = self.right_style;
            flags |= frust::authoring::ChangeFlags::PAINT;
        }
        if prev.divider != self.divider {
            element.divider = self.divider;
            flags |= frust::authoring::ChangeFlags::PAINT;
        }
        if prev.stacked != self.stacked || (prev.ratio - self.ratio).abs() > 0.0001 {
            element.stacked = self.stacked;
            element.ratio = self.ratio;
            flags |= frust::authoring::ChangeFlags::LAYOUT | frust::authoring::ChangeFlags::PAINT;
        }
        flags
            | frust::authoring::rebuild_child(&prev.left, &self.left, &mut element.left, ctx)
            | frust::authoring::rebuild_child(&prev.right, &self.right, &mut element.right, ctx)
    }

    fn teardown(&self, element: &mut DiffPairRowWidget, ctx: &mut frust::authoring::BuildCtx<'_>) {
        frust::authoring::teardown_child(&self.left, &mut element.left, ctx);
        frust::authoring::teardown_child(&self.right, &mut element.right, ctx);
    }
}

impl frust::authoring::Widget for DiffPairRowWidget {
    fn layout(
        &mut self,
        ctx: &mut frust::authoring::LayoutCtx,
        bc: &frust::authoring::BoxConstraints,
    ) -> frust::kurbo::Size {
        let avail_w = if bc.max().width.is_finite() {
            bc.max().width.max(0.0)
        } else {
            800.0
        };
        if !self.stacked {
            let usable = (avail_w - DIFF_GAP).max(0.0);
            let lw = (usable * self.ratio.clamp(0.1, 0.9)).floor();
            let rw = (avail_w - DIFF_GAP - lw).max(0.0);
            let lc = frust::authoring::BoxConstraints::new(
                frust::kurbo::Size::new(lw, 0.0),
                frust::kurbo::Size::new(lw, f64::INFINITY),
            );
            let rc = frust::authoring::BoxConstraints::new(
                frust::kurbo::Size::new(rw, 0.0),
                frust::kurbo::Size::new(rw, f64::INFINITY),
            );
            let ls = self.left.layout_child(ctx, &lc);
            let rs = self.right.layout_child(ctx, &rc);
            let h = ls.height.max(rs.height);
            self.left_rect = frust::kurbo::Rect::new(0.0, 0.0, lw, h);
            self.right_rect = frust::kurbo::Rect::new(lw + DIFF_GAP, 0.0, avail_w, h);
            self.left.set_origin(frust::kurbo::Point::new(0.0, 0.0));
            self.right
                .set_origin(frust::kurbo::Point::new(lw + DIFF_GAP, 0.0));
            self.width = avail_w;
            self.total_h = h;
            bc.constrain(frust::kurbo::Size::new(avail_w, h))
        } else {
            let cbc = frust::authoring::BoxConstraints::new(
                frust::kurbo::Size::new(avail_w, 0.0),
                frust::kurbo::Size::new(avail_w, f64::INFINITY),
            );
            let ls = self.left.layout_child(ctx, &cbc);
            let rs = self.right.layout_child(ctx, &cbc);
            let h = ls.height + DIFF_GAP + rs.height;
            self.left_rect = frust::kurbo::Rect::new(0.0, 0.0, avail_w, ls.height);
            self.right_rect =
                frust::kurbo::Rect::new(0.0, ls.height + DIFF_GAP, avail_w, h);
            self.left.set_origin(frust::kurbo::Point::new(0.0, 0.0));
            self.right
                .set_origin(frust::kurbo::Point::new(0.0, ls.height + DIFF_GAP));
            self.width = avail_w;
            self.total_h = h;
            bc.constrain(frust::kurbo::Size::new(avail_w, h))
        }
    }

    fn paint(
        &mut self,
        ctx: &mut frust::authoring::PaintCtx,
        scene: &mut dyn frust::authoring::PaintScene,
    ) {
        let origin = ctx.origin();
        let paint_cell = |scene: &mut dyn frust::authoring::PaintScene,
                          rect: frust::kurbo::Rect,
                          style: DiffCellStyle| {
            if rect.width() <= 0.0 || rect.height() <= 0.0 {
                return;
            }
            let top_left = frust::kurbo::Point::new(origin.x + rect.x0, origin.y + rect.y0);
            let size = frust::kurbo::Size::new(rect.width(), rect.height());
            if style.placeholder {
                scene.fill_rounded_rect(top_left, size, 3.0, style.bg);
                return;
            }
            if style.bg != clear() {
                scene.fill_rounded_rect(top_left, size, 3.0, style.bg);
            }
            if let Some(bar) = style.bar {
                scene.push_clip_rounded(top_left, size, 3.0);
                scene.fill_rect(top_left, frust::kurbo::Size::new(3.0, rect.height()), bar);
                scene.pop_clip();
            }
        };
        paint_cell(scene, self.left_rect, self.left_style);
        paint_cell(scene, self.right_rect, self.right_style);
        if self.stacked {
            scene.fill_rect(
                frust::kurbo::Point::new(origin.x, origin.y + self.left_rect.height()),
                frust::kurbo::Size::new(self.width, DIFF_GAP),
                self.divider,
            );
        } else {
            scene.fill_rect(
                frust::kurbo::Point::new(
                    origin.x + self.left_rect.width(),
                    origin.y,
                ),
                frust::kurbo::Size::new(DIFF_GAP, self.total_h),
                self.divider,
            );
        }
        self.left.paint_child(ctx, scene);
        self.right.paint_child(ctx, scene);
    }

    fn event(
        &mut self,
        ctx: &mut frust::authoring::EventCtx,
        event: &frust::authoring::InputEvent,
    ) -> frust::authoring::EventResult {
        let left = frust::authoring::route_event_single(&mut self.left, ctx, event);
        match left {
            frust::authoring::EventResult::Ignored => {
                frust::authoring::route_event_single(&mut self.right, ctx, event)
            }
            other => other,
        }
    }

    fn semantics(&self, ctx: &mut frust::authoring::SemanticsCtx) {
        self.left.semantics_child(ctx);
        self.right.semantics_child(ctx);
    }

    fn hit_test_self(&self) -> bool {
        false
    }

    frust::authoring::visit_children!(left, right);
}

fn diff_cell_style(
    changed: bool,
    add: bool,
    placeholder: bool,
    dark: bool,
    pal: &Palette,
) -> DiffCellStyle {
    if placeholder {
        return DiffCellStyle {
            bg: pal.code_bg,
            bar: None,
            placeholder: true,
        };
    }
    if !changed {
        return DiffCellStyle {
            bg: clear(),
            bar: None,
            placeholder: false,
        };
    }
    // CSS-style straight (unpremultiplied) RGBA, exactly as 0.47's styles.css
    // declares them; Frust premultiplies internally.
    let (bg, bar) = if dark {
        if add {
            (
                Color::from_rgba8(74, 222, 128, 36),
                Some(Color::from_rgba8(74, 222, 128, 209)),
            )
        } else {
            (
                Color::from_rgba8(248, 113, 113, 36),
                Some(Color::from_rgba8(248, 113, 113, 209)),
            )
        }
    } else if add {
        (
            Color::from_rgba8(22, 163, 74, 26),
            Some(Color::from_rgba8(22, 163, 74, 184)),
        )
    } else {
        (
            Color::from_rgba8(220, 38, 38, 26),
            Some(Color::from_rgba8(220, 38, 38, 184)),
        )
    };
    DiffCellStyle {
        bg,
        bar,
        placeholder: false,
    }
}

/// Read-only rendered Markdown block for one side of a diff row. Layout and
/// painting go through the editor's own renderer so headings, inline styles,
/// tables, lists, highlighted code, formulas and Mermaid blocks keep their
/// rendered appearance instead of falling back to raw Markdown text.
struct RenderedBlockView {
    markdown: String,
    style: frust_markdown_editor::EditorStyle,
    zoom: f32,
}

struct RenderedBlockWidget {
    markdown: String,
    style: frust_markdown_editor::EditorStyle,
    zoom: f32,
    /// Last laid-out width and its display list (size is the block height).
    rendered: Option<(f64, frust_markdown_editor::BlockScene)>,
}

impl<State: 'static> View<State> for RenderedBlockView {
    type Element = RenderedBlockWidget;

    fn build(&self, _ctx: &mut frust::authoring::BuildCtx<'_>) -> RenderedBlockWidget {
        RenderedBlockWidget {
            markdown: self.markdown.clone(),
            style: self.style,
            zoom: self.zoom,
            rendered: None,
        }
    }

    fn rebuild(
        &self,
        prev: &Self,
        element: &mut RenderedBlockWidget,
        _ctx: &mut frust::authoring::BuildCtx<'_>,
    ) -> frust::authoring::ChangeFlags {
        let mut flags = frust::authoring::ChangeFlags::NONE;
        if prev.markdown != self.markdown
            || prev.style != self.style
            || (prev.zoom - self.zoom).abs() > 0.001
        {
            element.markdown = self.markdown.clone();
            element.style = self.style;
            element.zoom = self.zoom;
            element.rendered = None;
            flags |= frust::authoring::ChangeFlags::LAYOUT
                | frust::authoring::ChangeFlags::PAINT;
        }
        flags
    }
}

impl frust::authoring::Widget for RenderedBlockWidget {
    fn layout(
        &mut self,
        _ctx: &mut frust::authoring::LayoutCtx,
        bc: &frust::authoring::BoxConstraints,
    ) -> frust::kurbo::Size {
        let width = if bc.max().width.is_finite() {
            bc.max().width.max(1.0)
        } else {
            400.0
        };
        let stale = !matches!(&self.rendered, Some((w, _)) if (*w - width).abs() < 0.5);
        if stale {
            let scene = frust_markdown_editor::render_block_scene(
                &self.markdown,
                width as f32,
                self.style,
                self.zoom,
                Some(crate::renderers::highlighter()),
                crate::renderers::all(),
            );
            let height = scene.size().height as f64;
            self.rendered = Some((width, scene));
            bc.constrain(frust::kurbo::Size::new(width, height))
        } else if let Some((_, scene)) = &self.rendered {
            bc.constrain(frust::kurbo::Size::new(width, scene.size().height as f64))
        } else {
            bc.constrain(frust::kurbo::Size::new(width, 1.0))
        }
    }

    fn paint(
        &mut self,
        ctx: &mut frust::authoring::PaintCtx,
        scene: &mut dyn frust::authoring::PaintScene,
    ) {
        let Some((_, block)) = &self.rendered else {
            return;
        };
        let origin = ctx.origin();
        let size = ctx.size();
        scene.push_transform(frust::kurbo::Affine::translate((origin.x, origin.y)));
        scene.push_clip(frust::kurbo::Point::ZERO, size);
        block.replay(scene);
        scene.pop_clip();
        scene.pop_transform();
    }

    fn hit_test_self(&self) -> bool {
        false
    }
}

fn diff_cell_child(
    row: Option<crate::diff::DiffRow>,
    block_style: frust_markdown_editor::EditorStyle,
    pal: &Palette,
) -> AnyView<State> {
    match row {
        Some(row) => any(Padding(
            inset(10.0, 6.0, 10.0, 6.0),
            RenderedBlockView {
                markdown: row.text,
                style: block_style,
                zoom: 1.0,
            },
        )),
        None => any(
            SizedBox(None, Some(0.0))
                .child(any(colored_box::<State>().fill(clear()))),
        ),
    }
}

/// Aligned read-only block grid for the compare view's 差异 mode. Every pair
/// of blocks shares a row, additions/removals show a neutral placeholder on
/// the opposite side and a single scroll view keeps both columns in lockstep.
fn diff_pairs_view(
    state: &mut State,
    pal: &Palette,
    pairs: Vec<crate::diff::DiffPair>,
    dark: bool,
) -> AnyView<State> {
    let p = *pal;
    let stacked = state.split_axis == SplitAxis::Horizontal;
    let ratio = (state.compare_split.clamp(MIN_SPLIT, MAX_SPLIT) / 100.0) as f64;
    // Render each block as its own full-width document: the editor's fill
    // padding is removed because the diff cell already provides its inset.
    let mut block_style = theme::editor_style(state.appearance);
    block_style.typography.fill_padding = 0.0;
    let mut col = column().cross_axis(CrossAxisAlignment::Stretch).gap(2.0);
    if pairs.is_empty() {
        let empty = if state.lang.is_en() {
            "(empty document)"
        } else {
            "（空文档）"
        };
        col = col.child(any(Padding(
            inset(18.0, 14.0, 18.0, 14.0),
            text(empty.to_string()).size(12.5).color(p.muted),
        )));
    }
    for pair in pairs {
        let left_style = match pair.left.as_ref() {
            Some(row) => diff_cell_style(row.changed, false, false, dark, &p),
            None => diff_cell_style(true, false, true, dark, &p),
        };
        let right_style = match pair.right.as_ref() {
            Some(row) => diff_cell_style(row.changed, true, false, dark, &p),
            None => diff_cell_style(true, true, true, dark, &p),
        };
        let left_child = diff_cell_child(pair.left, block_style, &p);
        let right_child = diff_cell_child(pair.right, block_style, &p);
        col = col.child(any(DiffPairRow::<State> {
            left: left_child,
            right: right_child,
            left_style,
            right_style,
            stacked,
            ratio,
            divider: p.border,
        }));
    }
    let sheet = container(
        container(Padding(inset(10.0, 10.0, 10.0, 10.0), col)).fill(p.paper),
    )
    .fill(p.paper);
    let sv: frust::ScrollView<State> = scroll_view(container(sheet).fill(p.editor_bg))
        .controller(state.diff_left.clone());
    any(sv)
}

fn pane_view(state: &mut State, pal: &Palette, kind: PaneKind) -> AnyView<State> {
    let doc = &state.docs[state.active_index()];
    let snapshot = pane_editor(doc, kind);
    let p = *pal;
    let view = markdown_editor(snapshot)
        .toolbar(false)
        .status_bar(false)
        .context_menu(kind != PaneKind::Mirror)
        .view(move |s: &mut State, action| {
            let ai = s.active_index();
            if kind == PaneKind::Mirror {
                let scrolled;
                let mut zoom_changed: Option<f32> = None;
                {
                    let Some(m) = s.docs[ai].mirror.as_mut() else {
                        return;
                    };
                    let before_y = m.scroll_y;
                    let output = m.update(action);
                    scrolled = (m.scroll_y - before_y).abs() > 0.01;
                    for ev in &output.events {
                        if let Event::ZoomChanged(z) = ev {
                            zoom_changed = Some(*z);
                        }
                    }
                }
                if let Some(z) = zoom_changed {
                    s.compare_render_zoom =
                        z.clamp(crate::app::ZOOM_MIN, crate::app::ZOOM_MAX);
                    s.compare_side = CompareSide::Render;
                    s.apply_compare_zoom();
                }
                if scrolled && zoom_changed.is_none() {
                    s.sync_compare_scroll(CompareSide::Render);
                }
                return;
            }

            // 0.47 paste modes: 保留格式 / 纯文本 / Markdown / 图片 handled at
            // the action boundary before the editor's own plain insertion.
            // The secondary pane edits its own state (its layout may differ
            // from the primary pane's), so keep the pre-edit snapshot to
            // commit onto the primary undo stack below.
            let pre_split = if kind == PaneKind::Split {
                s.docs[ai]
                    .split
                    .as_ref()
                    .map(|ed| (ed.doc.clone(), ed.sel))
            } else {
                None
            };
            let mut consumed = false;
            if let Some(text) = action.paste_text().map(str::to_owned) {
                let mode = s.paste_mode;
                let doc = &mut s.docs[ai];
                let edited = match kind {
                    PaneKind::Split => doc.split.as_mut(),
                    _ => Some(&mut doc.editor),
                };
                if let Some(ed) = edited {
                    consumed = crate::paste::handle_text_paste(ed, &text, mode);
                }
            }

            let mut changed = false;
            let mut moved = false;
            let mut scrolled = false;
            let mut zoom_changed: Option<f32> = None;
            let mut formula_clicked: Option<FormulaDialog> = None;
            let mut mermaid_clicked: Option<MermaidDialog> = None;

            if !consumed {
                let doc = &mut s.docs[ai];
                let before_y;
                let output;
                match kind {
                    PaneKind::Split => {
                        let Some(ed) = doc.split.as_mut() else {
                            return;
                        };
                        before_y = ed.scroll_y;
                        output = ed.update(action);
                        scrolled = (ed.scroll_y - before_y).abs() > 0.01;
                    }
                    _ => {
                        before_y = doc.editor.scroll_y;
                        output = doc.editor.update(action);
                        scrolled = (doc.editor.scroll_y - before_y).abs() > 0.01;
                    }
                }
                for ev in &output.events {
                    match ev {
                        Event::Changed => changed = true,
                        Event::SelectionChanged => moved = true,
                        Event::ZoomChanged(z) => zoom_changed = Some(*z),
                        Event::FormulaClicked {
                            block,
                            start,
                            end,
                            display,
                            tex,
                        } if kind == PaneKind::Primary => {
                            formula_clicked = Some(FormulaDialog {
                                block: *block,
                                start: *start,
                                end: *end,
                                display: *display,
                                tex: tex.clone(),
                                valid: crate::formula::formula_valid(tex),
                            });
                        }
                        Event::MermaidClicked { block, code } if kind == PaneKind::Primary => {
                            mermaid_clicked = Some(MermaidDialog {
                                block: *block,
                                code: code.clone(),
                                valid: crate::mermaid::mermaid_valid(code),
                            });
                        }
                        _ => {}
                    }
                }
            } else {
                changed = true;
                moved = true;
            }

            match kind {
                PaneKind::Primary => {
                    if s.view_mode == DocMode::Compare {
                        if let Some(z) = zoom_changed {
                            s.compare_source_zoom =
                                z.clamp(crate::app::ZOOM_MIN, crate::app::ZOOM_MAX);
                            s.compare_side = CompareSide::Source;
                            s.apply_compare_zoom();
                        }
                        if changed {
                            s.refresh_compare_mirror();
                        }
                        if scrolled && zoom_changed.is_none() {
                            s.sync_compare_scroll(CompareSide::Source);
                        }
                    } else {
                        if let Some(z) = zoom_changed {
                            let z = z.clamp(crate::app::ZOOM_MIN, crate::app::ZOOM_MAX);
                            let doc = &mut s.docs[ai];
                            doc.zoom = z;
                            if let Some(sp) = doc.split.as_mut() {
                                sp.set_zoom(z);
                            }
                        }
                        if changed {
                            let doc = &mut s.docs[ai];
                            doc.sync_mirror();
                            doc.sync_split_from_primary();
                        }
                    }
                }
                PaneKind::Split => {
                    if let Some(z) = zoom_changed {
                        let z = z.clamp(crate::app::ZOOM_MIN, crate::app::ZOOM_MAX);
                        let doc = &mut s.docs[ai];
                        doc.zoom = z;
                        if let Some(sp) = doc.split.as_mut() {
                            sp.set_zoom(z);
                        }
                    }
                    if changed {
                        let doc = &mut s.docs[ai];
                        if let Some((prev_doc, prev_sel)) = pre_split {
                            doc.editor.undo.push(
                                markdown_editor_core::editor::Snapshot {
                                    doc: prev_doc,
                                    sel: prev_sel,
                                },
                            );
                            if doc.editor.undo.len() > 300 {
                                doc.editor.undo.remove(0);
                            }
                            doc.editor.redo.clear();
                        }
                        doc.sync_primary_from_split();
                        doc.sync_mirror();
                    }
                }
                PaneKind::Mirror => {}
            }

            if let Some(dialog) = formula_clicked {
                s.formula_edit = Some(dialog);
                s.mermaid_edit = None;
                s.popup = Popup::None;
                // Focus the popup field and place the caret at the end of the code.
                s.formula_focus.request();
            }
            if let Some(dialog) = mermaid_clicked {
                s.mermaid_edit = Some(dialog);
                s.formula_edit = None;
                s.popup = Popup::None;
                // Focus the popup field and place the caret at the end of the code.
                s.mermaid_focus.request();
            }
            if changed || moved {
                s.sync_table_tab();
            }
        });
    any(container(view).fill(p.editor_bg))
}

// ---------------------------------------------------------------------------
// Find bar
// ---------------------------------------------------------------------------

fn bar_btn(
    label: String,
    key: String,
    active: bool,
    hover: &Option<String>,
    pal: &Palette,
    on_press: impl Fn(&mut State) + 'static,
) -> AnyView<State> {
    let p = *pal;
    let hov = is_hover(hover, &key);
    let bg = if active {
        p.accent_weak
    } else if hov {
        p.hover
    } else {
        p.panel
    };
    let fg = if active { p.accent } else { p.text };
    let body = container(
        GestureDetector(Padding(inset(9.0, 4.0, 9.0, 4.0), text(label).size(11.5).color(fg)))
            .on_tap(on_press),
    )
    .fill(bg)
    .radius(4.0)
    .border(if active { p.accent } else { p.border }, 1.0);
    hover_wrap(any(body), key)
}

fn find_bar(state: &State, pal: &Palette) -> AnyView<State> {
    let hover = &state.hover;
    let lang = state.lang;
    let p = *pal;
    let matches = state.find_matches();
    let n = matches.len();
    let count_label = if state.find.query.is_empty() {
        String::new()
    } else if n == 0 {
        t(lang, "未找到").to_string()
    } else {
        format!("{}/{}", (state.find.index.min(n.saturating_sub(1))) + 1, n)
    };

    let query_input = SizedBox(Some(180.0), Some(28.0)).child(
        text_input(
            state.find.query.clone(),
            |s: &mut State, v: String| {
                s.find.query = v;
                s.find.index = 0;
            },
        )
        .placeholder(t(lang, "查找内容").to_string()),
    );
    let replace_input = SizedBox(Some(180.0), Some(28.0)).child(
        text_input(
            state.find.replace.clone(),
            |s: &mut State, v: String| {
                s.find.replace = v;
            },
        )
        .placeholder(t(lang, "替换内容").to_string()),
    );

    let can_step = n > 0;
    let bar = row()
        .cross_axis(CrossAxisAlignment::Center)
        .gap(6.0)
        .child(any(text(t(lang, "查找内容").to_string()).size(11.5).color(p.muted)))
        .child(any(query_input))
        .child(any(bar_btn(
            t(lang, "上一个").to_string(),
            "fb-prev".into(),
            false,
            hover,
            pal,
            |s| {
                if s.find_matches().is_empty() {
                    return;
                }
                s.step_match(false);
            },
        )))
        .child(any(bar_btn(
            t(lang, "下一个").to_string(),
            "fb-next".into(),
            false,
            hover,
            pal,
            |s| {
                if s.find_matches().is_empty() {
                    return;
                }
                s.step_match(true);
            },
        )))
        .child(any(bar_btn(
            "Aa".to_string(),
            "fb-case".into(),
            state.find.case_sensitive,
            hover,
            pal,
            |s| {
                s.find.case_sensitive = !s.find.case_sensitive;
                s.find.index = 0;
            },
        )))
        .child(any(bar_btn(
            t(lang, "全字匹配").to_string(),
            "fb-word".into(),
            state.find.whole_word,
            hover,
            pal,
            |s| {
                s.find.whole_word = !s.find.whole_word;
                s.find.index = 0;
            },
        )))
        .child(any(
            SizedBox(Some(70.0), None).child(
                Align(
                    Alignment::new(-1.0, 0.0),
                    text(count_label).size(11.5).color(p.muted),
                ),
            ),
        ))
        .flex(1, filler(clear()))
        .child(any(text(t(lang, "替换为").to_string()).size(11.5).color(p.muted)))
        .child(any(replace_input))
        .child(any(bar_btn(
            t(lang, "替换").to_string(),
            "fb-replace".into(),
            false,
            hover,
            pal,
            |s| s.replace_one(),
        )))
        .child(any(bar_btn(
            t(lang, "全部替换").to_string(),
            "fb-replaceall".into(),
            false,
            hover,
            pal,
            |s| s.replace_all(),
        )))
        .child(mini_btn(icons::X, "关闭", "fb-close".into(), 24.0, 15.0, hover, pal, |s| {
            s.find.open = false;
        }));

    let can_step = can_step;
    let _ = can_step;
    any(
        column()
            .cross_axis(CrossAxisAlignment::Stretch)
            .child(any(SizedBox(None, Some(40.0)).child(
                Padding(
                    inset(12.0, 5.0, 12.0, 5.0),
                    bar,
                ),
            )))
            .child(any(SizedBox(None, Some(1.0)).child(
                colored_box::<State>().fill(p.border).expand(),
            ))),
    )
}

// ---------------------------------------------------------------------------
// Status bar (26 px)
// ---------------------------------------------------------------------------

fn status_bar(state: &State, pal: &Palette) -> AnyView<State> {
    let pal = *pal;
    let lang = state.lang;
    let doc = state.doc();
    let mode = state.view_mode;
    let compare = mode == DocMode::Compare;
    let words = doc.editor.word_count();
    let chars = crate::app::char_count_without_whitespace(&doc.markdown());
    let dirty = doc.is_dirty();
    let state_label = match mode {
        DocMode::Reading => t(lang, "只读阅读"),
        DocMode::Compare => t(
            lang,
            if state.diff_mode {
                "差异对比"
            } else {
                "源码对照"
            },
        ),
        DocMode::Source => t(lang, "源码编辑"),
        DocMode::Render => t(lang, "编辑中"),
    };
    let page_label = format!(
        "{} · {}",
        state.page.label(lang),
        t(lang, if state.paginated { "分页状态" } else { "连续" })
    );
    let mode_label = if compare {
        format!(
            "{} · {}",
            t(lang, "对照模式"),
            state.split_axis.label(lang)
        )
    } else {
        mode.status_label(lang).to_string()
    };
    let split_label: Option<String> = if state.split_visible() && !compare {
        Some(
            t(
                lang,
                if mode == DocMode::Reading {
                    "分屏 · 阅读预览"
                } else {
                    "分屏 · 双栏可编辑"
                },
            )
            .to_string(),
        )
    } else {
        None
    };
    let zoom_label = if compare {
        format!(
            "{} {}% · {} {}%",
            t(lang, "源码"),
            (state.compare_source_zoom * 100.0).round() as i32,
            t(lang, "渲染"),
            (state.compare_render_zoom * 100.0).round() as i32
        )
    } else {
        format!("{}%", (doc.zoom * 100.0).round() as i32)
    };
    let selection = state.selected_counts();
    let (word_label, char_label) = match selection {
        Some((sel_words, sel_chars)) => (
            format!("{} {sel_words}", t(lang, "所选字数")),
            format!("{} {sel_chars}", t(lang, "所选字符数")),
        ),
        None => (
            format!("{} {words}", t(lang, "字数")),
            format!("{} {chars}", t(lang, "字符数")),
        ),
    };
    let encoding = doc.meta.encoding.to_uppercase();
    let eol = doc.meta.eol.to_uppercase();
    let doc_count = state.docs.len();
    let count_label = if lang.is_en() {
        format!("{doc_count} document{}", if doc_count == 1 { "" } else { "s" })
    } else {
        format!("{doc_count} 个文档")
    };
    let message = if dirty {
        t(lang, "未保存").to_string()
    } else if state.message.is_empty() {
        t(lang, "就绪").to_string()
    } else {
        state.message.clone()
    };

    let cell = |content: String, color: Color| {
        any(Padding(
            inset(10.0, 0.0, 10.0, 0.0),
            Align(
                Alignment::new(-1.0, 0.0),
                text(content).size(11.0).color(color),
            ),
        ))
    };
    let msg_color = if dirty { pal.dirty } else { pal.muted };

    let mut row_view = row()
        .cross_axis(CrossAxisAlignment::Stretch)
        .child(cell(message, msg_color))
        .child(cell(state_label.to_string(), pal.muted))
        .child(cell(count_label, pal.muted));
    if let Some(label) = split_label {
        row_view = row_view.child(cell(label, pal.muted));
    }
    row_view = row_view
        .child(cell(word_label, pal.muted))
        .child(cell(char_label, pal.muted))
        .child(cell(encoding, pal.muted))
        .child(cell(eol, pal.muted))
        .flex(1, filler(pal.panel))
        .child(cell(
            page_label,
            if state.paginated { pal.accent } else { pal.muted },
        ))
        .child(cell(mode_label.to_string(), pal.muted))
        .child(cell(zoom_label, pal.muted));

    any(
        column()
            .cross_axis(CrossAxisAlignment::Stretch)
            .child(any(SizedBox(None, Some(1.0)).child(
                colored_box::<State>().fill(pal.border).expand(),
            )))
            .child(any(SizedBox(None, Some(25.0)).child(row_view))),
    )
}

// ---------------------------------------------------------------------------
// Dialogs
// ---------------------------------------------------------------------------

fn scrim(pal: &Palette) -> AnyView<State> {
    any(colored_box::<State>().fill(pal.scrim).expand())
}

fn dialog_button(
    label: String,
    key: String,
    primary: bool,
    hover: &Option<String>,
    pal: &Palette,
    on_press: impl Fn(&mut State) + 'static,
) -> AnyView<State> {
    let p = *pal;
    let hov = is_hover(hover, &key);
    let bg = if primary {
        p.accent
    } else if hov {
        p.hover
    } else {
        clear()
    };
    let fg = if primary { p.accent_fg } else { p.text };
    let body = container(
        GestureDetector(Padding(
            inset(16.0, 6.0, 16.0, 6.0),
            Align(Alignment::CENTER, text(label).size(12.5).color(fg)),
        ))
        .on_tap(on_press),
    )
    .fill(bg)
    .radius(4.0)
    .border(if primary { p.accent } else { p.border }, 1.0);
    hover_wrap(any(body), key)
}

fn dialog_panel(
    title: String,
    width: f64,
    pal: &Palette,
    body: Vec<AnyView<State>>,
    buttons: Vec<AnyView<State>>,
) -> AnyView<State> {
    let mut col = column()
        .gap(12.0)
        .child(any(
            text(title)
                .size(16.0)
                .color(pal.text)
                .weight(FontWeight::SEMI_BOLD),
        ));
    for b in body {
        col = col.child(any(b));
    }
    if !buttons.is_empty() {
        col = col.child(any(
            row()
                .gap(8.0)
                .main_axis(frust::MainAxisAlignment::End)
                .children(buttons),
        ));
    }
    any(Align(
        Alignment::CENTER,
        SizedBox(
            Some(width),
            None,
        )
        .child(
            container(Padding(inset(24.0, 18.0, 24.0, 16.0), col))
                .fill(pal.paper)
                .radius(8.0)
                .border(pal.border, 1.0),
        ),
    ))
}

fn dialog_text(content: String, size: f64, color: Color) -> AnyView<State> {
    any(text(content).size(size as f32).color(color))
}

fn labeled_input(
    label: String,
    value: String,
    placeholder: String,
    width: f64,
    pal: &Palette,
    on_change: impl Fn(&mut State, String) + 'static,
) -> AnyView<State> {
    any(row()
        .cross_axis(CrossAxisAlignment::Center)
        .gap(8.0)
        .child(any(text(label).size(12.0).color(pal.muted)))
        .child(any(
            SizedBox(Some(width), Some(30.0)).child(text_input(value, on_change).placeholder(placeholder)),
        )))
}

fn choice_btn(
    label: String,
    key: String,
    active: bool,
    hover: &Option<String>,
    pal: &Palette,
    on_press: impl Fn(&mut State) + 'static,
) -> AnyView<State> {
    let p = *pal;
    let hov = is_hover(hover, &key);
    let bg = if active {
        p.accent_weak
    } else if hov {
        p.hover
    } else {
        p.panel
    };
    let fg = if active { p.accent } else { p.text };
    let body = container(
        GestureDetector(Padding(inset(12.0, 5.0, 12.0, 5.0), text(label).size(12.0).color(fg)))
            .on_tap(on_press),
    )
    .fill(bg)
    .radius(4.0)
    .border(if active { p.accent } else { p.border }, 1.0);
    hover_wrap(any(body), key)
}

// ---------------------------------------------------------------------------
// Formula editor (hover + click-to-edit)
// ---------------------------------------------------------------------------

fn apply_formula_text(s: &mut State, value: String) {
    let Some(mut dialog) = s.formula_edit.clone() else {
        return;
    };
    dialog.tex = value;
    dialog.valid = crate::formula::formula_valid(&dialog.tex);
    let trimmed_len = dialog.tex.trim().chars().count();
    let ai = s.active_index();
    let doc = &mut s.docs[ai];
    doc.editor.set_formula(
        dialog.block,
        dialog.start,
        dialog.end,
        dialog.display,
        &dialog.tex,
    );
    dialog.end = if dialog.display {
        trimmed_len
    } else {
        dialog.start + trimmed_len + 2
    };
    doc.sync_mirror();
    doc.sync_split_from_primary();
    s.formula_edit = Some(dialog);
}

fn apply_mermaid_text(s: &mut State, value: String) {
    let Some(mut dialog) = s.mermaid_edit.clone() else {
        return;
    };
    dialog.code = value;
    dialog.valid = crate::mermaid::mermaid_valid(&dialog.code);
    let ai = s.active_index();
    let doc = &mut s.docs[ai];
    doc.editor.set_mermaid(dialog.block, &dialog.code);
    doc.sync_mirror();
    doc.sync_split_from_primary();
    s.mermaid_edit = Some(dialog);
}

fn apply_custom_align(s: &mut State, block: usize, align: TextAlign) {
    let ai = s.active_index();
    let doc = &mut s.docs[ai];
    doc.editor.set_block_align(block, align);
    doc.sync_mirror();
    doc.sync_split_from_primary();
}

fn apply_block_scale(s: &mut State, block: usize, scale: f32) {
    let ai = s.active_index();
    let doc = &mut s.docs[ai];
    doc.editor.set_block_scale(block, scale);
    doc.sync_mirror();
    doc.sync_split_from_primary();
}

fn editor_block_scale(state: &State, block: usize) -> f32 {
    state
        .docs
        .get(state.active_index())
        .and_then(|d| d.editor.doc.blocks.get(block))
        .map(|b| b.scale)
        .unwrap_or(1.0)
        .clamp(0.5, 2.5)
}

fn editor_size_row(
    state: &State,
    block: usize,
    pal: &Palette,
    prefix: &str,
) -> AnyView<State> {
    let lang = state.lang;
    let hover = state.hover.clone();
    let scale = editor_block_scale(state, block);
    let pct = (scale * 100.0).round() as i32;
    let minus = (scale - 0.1).clamp(0.5, 2.5);
    let plus = (scale + 0.1).clamp(0.5, 2.5);
    any(row()
        .cross_axis(CrossAxisAlignment::Center)
        .gap(6.0)
        .child(any(text(t(lang, "大小")).size(11.5).color(pal.muted)))
        .child(any(bar_btn(
            "−".to_string(),
            format!("{prefix}-scale-minus"),
            false,
            &hover,
            pal,
            move |s| apply_block_scale(s, block, minus),
        )))
        .child(any(
            SizedBox(Some(42.0), None).child(
                text(format!("{pct}%"))
                    .size(11.5)
                    .color(pal.text)
                    .weight(FontWeight::LIGHT),
            ),
        ))
        .child(any(bar_btn(
            "+".to_string(),
            format!("{prefix}-scale-plus"),
            false,
            &hover,
            pal,
            move |s| apply_block_scale(s, block, plus),
        )))
        .child(any(bar_btn(
            t(lang, "重置").to_string(),
            format!("{prefix}-scale-reset"),
            pct == 100,
            &hover,
            pal,
            move |s| apply_block_scale(s, block, 1.0),
        ))))
}

fn editor_alignment_row(
    state: &State,
    block: usize,
    pal: &Palette,
    prefix: &str,
) -> AnyView<State> {
    let lang = state.lang;
    let hover = state.hover.clone();
    let align = state
        .docs
        .get(state.active_index())
        .and_then(|d| d.editor.doc.blocks.get(block))
        .map(|b| b.align)
        .unwrap_or(TextAlign::Center);
    any(row()
        .cross_axis(CrossAxisAlignment::Center)
        .gap(6.0)
        .child(any(text(t(lang, "对齐")).size(11.5).color(pal.muted)))
        .child(any(bar_btn(
            t(lang, "左对齐").to_string(),
            format!("{prefix}-align-left"),
            align == TextAlign::Left,
            &hover,
            pal,
            move |s| apply_custom_align(s, block, TextAlign::Left),
        )))
        .child(any(bar_btn(
            t(lang, "居中").to_string(),
            format!("{prefix}-align-center"),
            align == TextAlign::Center,
            &hover,
            pal,
            move |s| apply_custom_align(s, block, TextAlign::Center),
        )))
        .child(any(bar_btn(
            t(lang, "右对齐").to_string(),
            format!("{prefix}-align-right"),
            align == TextAlign::Right,
            &hover,
            pal,
            move |s| apply_custom_align(s, block, TextAlign::Right),
        ))))
}

struct MermaidPreview {
    code: String,
    error: Color,
    page: Color,
    ink: Color,
    accent: Color,
    scale: f32,
}

struct MermaidPreviewWidget {
    code: String,
    error: Color,
    page: Color,
    ink: Color,
    accent: Color,
    scale: f32,
}

impl<State: 'static> View<State> for MermaidPreview {
    type Element = MermaidPreviewWidget;

    fn build(&self, _ctx: &mut frust::authoring::BuildCtx<'_>) -> MermaidPreviewWidget {
        MermaidPreviewWidget {
            code: self.code.clone(),
            error: self.error,
            page: self.page,
            ink: self.ink,
            accent: self.accent,
            scale: self.scale,
        }
    }

    fn rebuild(
        &self,
        prev: &Self,
        element: &mut MermaidPreviewWidget,
        _ctx: &mut frust::authoring::BuildCtx<'_>,
    ) -> frust::authoring::ChangeFlags {
        let mut flags = frust::authoring::ChangeFlags::NONE;
        if prev.code != self.code {
            element.code = self.code.clone();
            flags |= frust::authoring::ChangeFlags::PAINT;
        }
        if prev.error != self.error {
            element.error = self.error;
            flags |= frust::authoring::ChangeFlags::PAINT;
        }
        if prev.page != self.page || prev.ink != self.ink || prev.accent != self.accent {
            element.page = self.page;
            element.ink = self.ink;
            element.accent = self.accent;
            flags |= frust::authoring::ChangeFlags::PAINT;
        }
        if (prev.scale - self.scale).abs() > 0.001 {
            element.scale = self.scale;
            flags |= frust::authoring::ChangeFlags::PAINT;
        }
        flags
    }
}

impl frust::authoring::Widget for MermaidPreviewWidget {
    fn layout(
        &mut self,
        _ctx: &mut frust::authoring::LayoutCtx,
        bc: &frust::authoring::BoxConstraints,
    ) -> frust::kurbo::Size {
        bc.constrain(frust::kurbo::Size::new(520.0, 170.0))
    }

    fn paint(
        &mut self,
        ctx: &mut frust::authoring::PaintCtx,
        scene: &mut dyn frust::authoring::PaintScene,
    ) {
        use frust_markdown_editor::extension::{
            Font, Point as FPoint, Rectangle as FRect, Text as FText, TextAlign as FAlign,
            TextBaseline as FBaseline,
        };
        let origin = ctx.origin();
        let size = ctx.size();
        let (w, h) = (size.width as f32, size.height as f32);
        let core = |c: Color| {
            let v = c.to_rgba8();
            frust_markdown_editor::Color::from_rgba8(v.r, v.g, v.b, v.a as f32 / 255.0)
        };
        let error = core(self.error);
        let mut frame =
            frust_markdown_editor::preview_frame(frust_markdown_editor::geometry::Size::new(w, h));
        let bounds = FRect {
            x: 12.0,
            y: 10.0,
            width: (w - 24.0).max(10.0),
            height: (h - 20.0).max(10.0),
        };
        let mermaid_theme = crate::mermaid::MermaidThemeSpec::from_colors(
            core(self.page),
            core(self.ink),
            core(self.accent),
        );
        let drawn = crate::mermaid::draw_preview(
            &mut frame,
            bounds,
            &self.code,
            mermaid_theme,
            self.scale,
        );
        if !drawn {
            frame.fill_text(FText {
                content: "Mermaid 语法错误".to_string(),
                position: FPoint::new(w / 2.0, h / 2.0 - 9.0),
                color: error,
                size: 13.5,
                line_height: Some(18.0),
                font: Font::Sans,
                align_x: FAlign::Center,
                align_y: FBaseline::Top,
            });
        }
        scene.push_transform(frust::kurbo::Affine::translate((origin.x, origin.y)));
        // Clip in the translated local coordinate space (frame coordinates).
        scene.push_clip(frust::kurbo::Point::ZERO, size);
        frust_markdown_editor::replay_preview_frame(&frame, scene);
        scene.pop_clip();
        scene.pop_transform();
    }
}

struct FormulaPreview {
    tex: String,
    ink: Color,
    error: Color,
    scale: f32,
}

struct FormulaPreviewWidget {
    tex: String,
    ink: Color,
    error: Color,
    scale: f32,
}

impl<State: 'static> View<State> for FormulaPreview {
    type Element = FormulaPreviewWidget;

    fn build(&self, _ctx: &mut frust::authoring::BuildCtx<'_>) -> FormulaPreviewWidget {
        FormulaPreviewWidget {
            tex: self.tex.clone(),
            ink: self.ink,
            error: self.error,
            scale: self.scale,
        }
    }

    fn rebuild(
        &self,
        prev: &Self,
        element: &mut FormulaPreviewWidget,
        _ctx: &mut frust::authoring::BuildCtx<'_>,
    ) -> frust::authoring::ChangeFlags {
        let mut flags = frust::authoring::ChangeFlags::NONE;
        if prev.tex != self.tex {
            element.tex = self.tex.clone();
            flags |= frust::authoring::ChangeFlags::PAINT;
        }
        if prev.ink != self.ink || prev.error != self.error {
            element.ink = self.ink;
            element.error = self.error;
            flags |= frust::authoring::ChangeFlags::PAINT;
        }
        if (prev.scale - self.scale).abs() > 0.001 {
            element.scale = self.scale;
            flags |= frust::authoring::ChangeFlags::PAINT;
        }
        flags
    }
}

impl frust::authoring::Widget for FormulaPreviewWidget {
    fn layout(
        &mut self,
        _ctx: &mut frust::authoring::LayoutCtx,
        bc: &frust::authoring::BoxConstraints,
    ) -> frust::kurbo::Size {
        bc.constrain(frust::kurbo::Size::new(420.0, 150.0))
    }

    fn paint(
        &mut self,
        ctx: &mut frust::authoring::PaintCtx,
        scene: &mut dyn frust::authoring::PaintScene,
    ) {
        use frust_markdown_editor::extension::{
            Font, Point as FPoint, Text as FText, TextAlign as FAlign, TextBaseline as FBaseline,
        };
        let origin = ctx.origin();
        let size = ctx.size();
        let (w, h) = (size.width as f32, size.height as f32);
        let core = |c: Color| {
            let v = c.to_rgba8();
            frust_markdown_editor::Color::from_rgba8(v.r, v.g, v.b, v.a as f32 / 255.0)
        };
        let ink = core(self.ink);
        let error = core(self.error);
        let mut frame =
            frust_markdown_editor::preview_frame(frust_markdown_editor::geometry::Size::new(w, h));
        let mut drawn = false;
        let want = 21.0 * self.scale.clamp(0.5, 2.5);
        if let Some(renderer) = frust_markdown_editor::extension::inline_math_renderer()
            && let Some(m) = renderer.measure(self.tex.trim(), want)
        {
            let fit = ((w - 20.0) / m.width.max(1.0))
                .min((h - 16.0) / (m.ascent + m.descent).max(1.0))
                .min(1.0)
                .max(0.1);
            let size = want * fit;
            let x = ((w - m.width * fit) / 2.0).max(10.0);
            let baseline = h / 2.0 + (m.ascent - m.descent) * fit / 2.0;
            renderer.draw(&mut frame, x, baseline, self.tex.trim(), size, ink);
            drawn = true;
        }
        if !drawn {
            frame.fill_text(FText {
                content: "公式语法错误".to_string(),
                position: FPoint::new(w / 2.0, h / 2.0 - 9.0),
                color: error,
                size: 13.5,
                line_height: Some(18.0),
                font: Font::Sans,
                align_x: FAlign::Center,
                align_y: FBaseline::Top,
            });
        }
        scene.push_transform(frust::kurbo::Affine::translate((origin.x, origin.y)));
        // Clip in the translated local coordinate space (frame coordinates).
        scene.push_clip(frust::kurbo::Point::ZERO, size);
        frust_markdown_editor::replay_preview_frame(&frame, scene);
        scene.pop_clip();
        scene.pop_transform();
    }
}

fn formula_editor_layer(state: &mut State, pal: &Palette) -> AnyView<State> {
    let Some(dialog) = state.formula_edit.clone() else {
        return any(colored_box::<State>().fill(clear()));
    };
    let lang = state.lang;
    let block_scale = editor_block_scale(state, dialog.block);
    // Alignment and size apply to block formulas / diagrams; an inline `$…$`
    // formula follows its paragraph's own alignment and text size.
    let align_row = if dialog.display {
        Some(editor_alignment_row(state, dialog.block, pal, "formula"))
    } else {
        None
    };
    let size_row = if dialog.display {
        Some(editor_size_row(state, dialog.block, pal, "formula"))
    } else {
        None
    };
    let p = *pal;
    let panel_w = 560.0_f64;
    let red = Color::from_rgba8(220, 38, 38, 255);
    // Eye-care paper and the surrounding workspace share almost the same
    // green, so the default light border disappears; use a deeper green-grey
    // frame for the dialog, input and preview.
    let eye_mode = state.appearance.resolved() == Appearance::Eye;
    let frame_border = if eye_mode {
        Color::from_rgb8(0x6f, 0x93, 0x77)
    } else {
        p.border
    };
    let frame_w = if eye_mode { 1.5 } else { 1.0 };
    let border_color = if dialog.valid { frame_border } else { red };
    let preview_border_w = if dialog.valid { frame_w } else { 1.5 };

    let header_left = row()
        .cross_axis(CrossAxisAlignment::Center)
        .gap(8.0)
        .child(any(
            text(t(lang, "公式编辑"))
                .size(14.5)
                .color(p.text)
                .weight(FontWeight::SEMI_BOLD),
        ))
        .child(any(text("LaTeX").size(11.5).color(p.muted)));
    let close = hover_wrap(
        any(
            GestureDetector(container(Padding(
                inset(7.0, 2.0, 7.0, 4.0),
                text("×").size(19.0).color(p.muted),
            )))
            .on_tap(|s: &mut State| {
                s.formula_edit = None;
            }),
        ),
        "formula-close".into(),
    );
    let header = row()
        .cross_axis(CrossAxisAlignment::Center)
        .main_axis(frust::MainAxisAlignment::SpaceBetween)
        .child(any(header_left))
        .child(close);

    let input = text_input(dialog.tex.clone(), |s: &mut State, v: String| {
        apply_formula_text(s, v)
    })
    .multiline(7)
    .focus_handle(state.formula_focus.clone());
    let input_box = container(Padding(inset(10.0, 10.0, 10.0, 10.0), input))
        .fill(p.panel)
        .radius(8.0)
        .border(frame_border, frame_w);

    let preview = FormulaPreview {
        tex: dialog.tex.clone(),
        ink: p.text,
        error: red,
        scale: block_scale,
    };
    let preview_box = container(Padding(
        inset(0.0, 0.0, 0.0, 0.0),
        SizedBox(Some(panel_w - 40.0), Some(150.0)).child(any(preview)),
    ))
    .fill(p.paper)
    .radius(8.0)
    .border(border_color, preview_border_w);

    let hint = text(t(lang, "输入会实时更新正文语法错误时节点处会显示红框提示"))
        .size(11.0)
        .color(p.muted);

    let mut col = column()
        .cross_axis(CrossAxisAlignment::Stretch)
        .gap(10.0)
        .child(any(header))
        .child(any(SizedBox(Some(panel_w - 40.0), Some(158.0)).child(input_box)))
        .child(any(preview_box));
    if let Some(align_row) = align_row {
        col = col.child(any(align_row));
    }
    if let Some(size_row) = size_row {
        col = col.child(any(size_row));
    }
    let col = col.child(any(hint));

    let panel = container(Padding(inset(20.0, 16.0, 20.0, 16.0), col))
        .fill(p.paper)
        .radius(12.0)
        .border(frame_border, frame_w);
    any(SizedBox(Some(panel_w), None).child(panel))
}

fn mermaid_editor_layer(state: &mut State, pal: &Palette) -> AnyView<State> {
    let Some(dialog) = state.mermaid_edit.clone() else {
        return any(colored_box::<State>().fill(clear()));
    };
    let lang = state.lang;
    let block_scale = editor_block_scale(state, dialog.block);
    let align_row = editor_alignment_row(state, dialog.block, pal, "mermaid");
    let size_row = editor_size_row(state, dialog.block, pal, "mermaid");
    let p = *pal;
    let panel_w = 560.0_f64;
    let red = Color::from_rgba8(220, 38, 38, 255);
    let eye_mode = state.appearance.resolved() == Appearance::Eye;
    let frame_border = if eye_mode {
        Color::from_rgb8(0x6f, 0x93, 0x77)
    } else {
        p.border
    };
    let frame_w = if eye_mode { 1.5 } else { 1.0 };
    let border_color = if dialog.valid { frame_border } else { red };
    let preview_border_w = if dialog.valid { frame_w } else { 1.5 };

    let header_left = row()
        .cross_axis(CrossAxisAlignment::Center)
        .gap(8.0)
        .child(any(
            text(t(lang, "图形编辑"))
                .size(14.5)
                .color(p.text)
                .weight(FontWeight::SEMI_BOLD),
        ))
        .child(any(text("Mermaid").size(11.5).color(p.muted)));
    let close = hover_wrap(
        any(
            GestureDetector(container(Padding(
                inset(7.0, 2.0, 7.0, 4.0),
                text("×").size(19.0).color(p.muted),
            )))
            .on_tap(|s: &mut State| {
                s.mermaid_edit = None;
            }),
        ),
        "mermaid-close".into(),
    );
    let header = row()
        .cross_axis(CrossAxisAlignment::Center)
        .main_axis(frust::MainAxisAlignment::SpaceBetween)
        .child(any(header_left))
        .child(close);

    let input = text_input(dialog.code.clone(), |s: &mut State, v: String| {
        apply_mermaid_text(s, v)
    })
    .multiline(7)
    .focus_handle(state.mermaid_focus.clone());
    let input_box = container(Padding(inset(10.0, 10.0, 10.0, 10.0), input))
        .fill(p.panel)
        .radius(8.0)
        .border(frame_border, frame_w);

    let preview = MermaidPreview {
        code: dialog.code.clone(),
        error: red,
        page: p.paper,
        ink: p.text,
        accent: p.accent,
        scale: block_scale,
    };
    let preview_box = container(Padding(
        inset(0.0, 0.0, 0.0, 0.0),
        SizedBox(Some(panel_w - 40.0), Some(170.0)).child(any(preview)),
    ))
    .fill(p.paper)
    .radius(8.0)
    .border(border_color, preview_border_w);

    let hint = text(t(lang, "输入会实时更新正文语法错误时节点处会显示红框提示"))
        .size(11.0)
        .color(p.muted);

    let col = column()
        .cross_axis(CrossAxisAlignment::Stretch)
        .gap(10.0)
        .child(any(header))
        .child(any(SizedBox(Some(panel_w - 40.0), Some(158.0)).child(input_box)))
        .child(any(preview_box))
        .child(any(align_row))
        .child(any(size_row))
        .child(any(hint));

    let panel = container(Padding(inset(20.0, 16.0, 20.0, 16.0), col))
        .fill(p.paper)
        .radius(12.0)
        .border(frame_border, frame_w);
    any(SizedBox(Some(panel_w), None).child(panel))
}

fn dialog_layer(state: &State, pal: &Palette, dialog: Dialog) -> AnyView<State> {
    let hover = &state.hover;
    let lang = state.lang;
    let p = *pal;

    match dialog {
        Dialog::About => {
            let body = vec![
                dialog_text(
                    format!("小文 Doc Lite v{APP_VERSION} · {}", t(lang, "多文件版")),
                    13.0,
                    p.accent,
                ),
                dialog_text(t(lang, "轻量、专注、Word 风格的 Markdown 桌面编辑器").to_string(), 12.5, p.text),
                dialog_text(format!("{}: {}, {}", t(lang, "作者"), t(lang, "王冠"), t(lang, "张熠")), 12.5, p.text),
                dialog_text(format!("© 2026 {}", t(lang, "保留作者署名权")), 12.0, p.muted),
                dialog_text(
                    t(
                        lang,
                        "以 Markdown 为原文，提供接近 Word 的浏览、排版、绘图与打印体验。",
                    )
                    .to_string(),
                    12.0,
                    p.text,
                ),
            ];
            let buttons = vec![dialog_button(
                t(lang, "知道了").to_string(),
                "dlg-ok".into(),
                true,
                hover,
                pal,
                |s| s.dialog = None,
            )];
            dialog_panel(t(lang, "关于小文 DocLite").to_string(), 460.0, pal, body, buttons)
        }
        Dialog::Shortcuts => {
            let text_body = "Ctrl+N    新建\nCtrl+O    打开\nCtrl+S    保存\nCtrl+Shift+S  另存为\nCtrl+W    关闭当前页签\nCtrl+F    查找\nCtrl+H    替换\nCtrl+P    打印预览\nCtrl+Z / Ctrl+Y    撤销 / 重做\nCtrl+B    加粗\nCtrl+I    斜体\nCtrl+滚轮    缩放当前视图";
            let body = vec![dialog_text(text_body.to_string(), 12.5, p.text)];
            let buttons = vec![dialog_button(
                t(lang, "知道了").to_string(),
                "dlg-ok".into(),
                true,
                hover,
                pal,
                |s| s.dialog = None,
            )];
            dialog_panel(t(lang, "快捷键").to_string(), 520.0, pal, body, buttons)
        }
        Dialog::PageSetup => page_setup_dialog(state, pal),
        Dialog::Export => {
            let item = |kind: ExportKind, title: String, desc: String, key: String| -> AnyView<State> {
                let hov = is_hover(hover, &key);
                let bg = if hov { p.hover } else { p.panel };
                let content = column()
                    .gap(2.0)
                    .child(any(text(title).size(12.5).color(p.text).weight(FontWeight::LIGHT)))
                    .child(any(text(desc).size(11.0).color(p.muted)));
                let view = SizedBox(Some(420.0), None).child(
                    GestureDetector(
                        container(Padding(inset(14.0, 9.0, 14.0, 9.0), content))
                            .fill(bg)
                            .radius(6.0)
                            .border(p.border, 1.0),
                    )
                    .on_tap(move |s: &mut State| s.export_doc(kind)),
                );
                hover_wrap(any(view), key)
            };
            let body = vec![
                item(
                    ExportKind::Docx,
                    t(lang, "Word 文档 (.docx)").to_string(),
                    t(lang, "按渲染版式导出：字体、行距、缩进、图片、表格、公式与图形").to_string(),
                    "ex-docx".into(),
                ),
                item(
                    ExportKind::Doc,
                    t(lang, "Word 97-2003 (.doc)").to_string(),
                    t(lang, "按渲染版式导出，Word / WPS 可直接打开").to_string(),
                    "ex-doc".into(),
                ),
                item(
                    ExportKind::Wps,
                    t(lang, "WPS 文档 (.wps)").to_string(),
                    t(lang, "按渲染版式导出，WPS Writer 可直接打开").to_string(),
                    "ex-wps".into(),
                ),
                item(
                    ExportKind::Pdf,
                    t(lang, "PDF (.pdf)").to_string(),
                    t(lang, "按页面设置输出渲染版式（含图片、公式、图形）").to_string(),
                    "ex-pdf".into(),
                ),
                item(
                    ExportKind::Html,
                    "HTML (.html)".to_string(),
                    "standalone HTML".to_string(),
                    "ex-html".into(),
                ),
                item(
                    ExportKind::Txt,
                    t(lang, "纯文本 (.txt)").to_string(),
                    t(lang, "去掉 Markdown 标记后的正文").to_string(),
                    "ex-txt".into(),
                ),
            ];
            let buttons = vec![dialog_button(
                t(lang, "取消").to_string(),
                "dlg-cancel".into(),
                false,
                hover,
                pal,
                |s| s.dialog = None,
            )];
            dialog_panel(t(lang, "导出文档").to_string(), 440.0, pal, body, buttons)
        }
        Dialog::InsertLink => {
            let body = vec![labeled_input(
                t(lang, "链接地址").to_string(),
                state.input1.clone(),
                "https://example.com".into(),
                320.0,
                pal,
                |s, v| s.input1 = v,
            )];
            let buttons = vec![
                dialog_button(t(lang, "取消").to_string(), "dlg-cancel".into(), false, hover, pal, |s| {
                    s.dialog = None
                }),
                dialog_button(t(lang, "确定").to_string(), "dlg-ok".into(), true, hover, pal, |s| {
                    let url = s.input1.trim().to_string();
                    s.dialog = None;
                    if !url.is_empty() {
                        s.doc_mut()
                            .editor
                            .execute(Command::InsertText(format!("[{}]({})", url, url)));
                    }
                }),
            ];
            dialog_panel(t(lang, "插入链接").to_string(), 480.0, pal, body, buttons)
        }
        Dialog::InsertImage => {
            let body = vec![
                labeled_input(
                    t(lang, "图片地址").to_string(),
                    state.input1.clone(),
                    "https://… 或 本地路径".into(),
                    320.0,
                    pal,
                    |s, v| s.input1 = v,
                ),
                labeled_input(
                    t(lang, "替代文字").to_string(),
                    state.input2.clone(),
                    String::new(),
                    320.0,
                    pal,
                    |s, v| s.input2 = v,
                ),
            ];
            let buttons = vec![
                dialog_button(t(lang, "取消").to_string(), "dlg-cancel".into(), false, hover, pal, |s| {
                    s.dialog = None
                }),
                dialog_button(t(lang, "确定").to_string(), "dlg-ok".into(), true, hover, pal, |s| {
                    let url = s.input1.trim().to_string();
                    let alt = s.input2.trim().to_string();
                    s.dialog = None;
                    if url.is_empty() {
                        return;
                    }
                    if std::path::Path::new(&url).is_file() {
                        run_cmd(s, Command::InsertImageFile(std::path::PathBuf::from(&url)));
                    } else {
                        run_cmd(s, Command::InsertImageLink { url, alt });
                    }
                }),
            ];
            dialog_panel(t(lang, "插入图片").to_string(), 480.0, pal, body, buttons)
        }
        Dialog::InsertMermaid => {
            let body = vec![
                any(
                    SizedBox(Some(440.0), None).child(
                        text_input(state.input1.clone(), |s: &mut State, v: String| s.input1 = v)
                            .multiline(6),
                    ),
                ),
                dialog_text(
                    t(
                        lang,
                        "支持流程图、时序图、甘特图等 Mermaid 语法；插入后可在渲染模式直接看到图形。",
                    )
                    .to_string(),
                    11.5,
                    p.muted,
                ),
            ];
            let buttons = vec![
                dialog_button(t(lang, "取消").to_string(), "dlg-cancel".into(), false, hover, pal, |s| {
                    s.dialog = None
                }),
                dialog_button(t(lang, "确定").to_string(), "dlg-ok".into(), true, hover, pal, |s| {
                    let code = s.input1.trim().to_string();
                    s.dialog = None;
                    if !code.is_empty() {
                        s.doc_mut()
                            .editor
                            .execute(Command::InsertText(format!("\n```mermaid\n{code}\n```\n")));
                    }
                }),
            ];
            dialog_panel(t(lang, "插入 Mermaid 图").to_string(), 540.0, pal, body, buttons)
        }
        Dialog::InsertFormula => {
            let body = vec![
                any(
                    SizedBox(Some(440.0), None).child(
                        text_input(state.input1.clone(), |s: &mut State, v: String| s.input1 = v)
                            .multiline(2),
                    ),
                ),
                dialog_text(
                    format!(
                        "{}\n{}",
                        t(lang, "示例：E = mc^2, \\frac{a}{b}, \\sum_{i=1}^{n} i。"),
                        t(lang, "作为独立公式块否则插入行内公式")
                    ),
                    11.5,
                    p.muted,
                ),
            ];
            let buttons = vec![
                dialog_button(t(lang, "取消").to_string(), "dlg-cancel".into(), false, hover, pal, |s| {
                    s.dialog = None
                }),
                dialog_button(t(lang, "确定").to_string(), "dlg-ok".into(), true, hover, pal, |s| {
                    let code = s.input1.trim().to_string();
                    s.dialog = None;
                    if !code.is_empty() {
                        s.doc_mut()
                            .editor
                            .execute(Command::InsertText(format!("\n```math\n{code}\n```\n")));
                    }
                }),
            ];
            dialog_panel(t(lang, "插入公式").to_string(), 500.0, pal, body, buttons)
        }
        Dialog::DocProperties(id) => {
            let doc = state.docs.iter().find(|d| d.id == id);
            let mut rows: Vec<AnyView<State>> = Vec::new();
            if let Some(doc) = doc {
                let md = doc.markdown();
                let path_text = match &doc.path {
                    Some(path) => path.display().to_string(),
                    None => t(lang, "尚未保存").to_string(),
                };
                let bytes = doc
                    .path
                    .as_ref()
                    .and_then(|path| std::fs::metadata(path).ok())
                    .map(|m| m.len())
                    .unwrap_or(md.len() as u64);
                let size_text = if bytes >= 1024 {
                    format!("{:.1} KB ({} 字节)", bytes as f64 / 1024.0, bytes)
                } else {
                    format!("{bytes} 字节")
                };
                let lines = md.lines().count();
                let words = doc.editor.word_count();
                let chars = crate::app::char_count_without_whitespace(&md);
                let pairs: Vec<(String, String)> = vec![
                    (t(lang, "文件名").to_string(), doc.title(lang)),
                    (
                        t(lang, "类型").to_string(),
                        "Markdown 文档 (*.md)".to_string(),
                    ),
                    (t(lang, "位置").to_string(), path_text),
                    (t(lang, "大小").to_string(), size_text),
                    (t(lang, "行数").to_string(), lines.to_string()),
                    (t(lang, "字数").to_string(), words.to_string()),
                    (t(lang, "字符数").to_string(), chars.to_string()),
                    (
                        t(lang, "编码").to_string(),
                        doc.meta.encoding.to_uppercase(),
                    ),
                    (t(lang, "换行符").to_string(), doc.meta.eol.to_uppercase()),
                ];
                for (label, value) in pairs {
                    rows.push(any(row()
                        .cross_axis(CrossAxisAlignment::Start)
                        .gap(10.0)
                        .child(any(SizedBox(Some(64.0), None).child(
                            text(label).size(12.0).color(p.muted),
                        )))
                        .child(any(SizedBox(Some(430.0), None).child(
                            text(value).size(12.0).color(p.text),
                        )))));
                }
            }
            let body = vec![any(column().gap(9.0).children(rows))];
            let buttons = vec![dialog_button(
                t(lang, "确定").to_string(),
                "dlg-ok".into(),
                true,
                hover,
                pal,
                |s| s.dialog = None,
            )];
            dialog_panel(t(lang, "属性").to_string(), 560.0, pal, body, buttons)
        }
        Dialog::ConfirmCloseMany { ids, keep } => {
            let body = vec![dialog_text(
                t(
                    lang,
                    "所选文档中有未保存的更改，继续操作将丢失这些更改。确定继续吗？",
                )
                .to_string(),
                12.5,
                p.text,
            )];
            let ids_save = ids.clone();
            let ids_discard = ids.clone();
            let buttons = vec![
                dialog_button(
                    t(lang, "保存").to_string(),
                    "dlg-save".into(),
                    true,
                    hover,
                    pal,
                    move |s: &mut State| {
                        s.dialog = None;
                        let mut ok = true;
                        for id in &ids_save {
                            let dirty = s
                                .docs
                                .iter()
                                .any(|d| d.id == *id && d.is_dirty());
                            if dirty && !s.save_doc_id(*id) {
                                ok = false;
                                break;
                            }
                        }
                        if ok {
                            let ids_now: Vec<u64> = ids_save.clone();
                            s.close_docs_by_id(&ids_now, keep);
                        }
                    },
                ),
                dialog_button(
                    t(lang, "不保存").to_string(),
                    "dlg-discard".into(),
                    false,
                    hover,
                    pal,
                    move |s: &mut State| {
                        s.dialog = None;
                        s.close_docs_by_id(&ids_discard, keep);
                    },
                ),
                dialog_button(
                    t(lang, "取消").to_string(),
                    "dlg-cancel".into(),
                    false,
                    hover,
                    pal,
                    |s: &mut State| s.dialog = None,
                ),
            ];
            dialog_panel(t(lang, "关闭").to_string(), 420.0, pal, body, buttons)
        }
        Dialog::ConfirmClose(i) => {
            let body = vec![dialog_text(
                t(lang, "当前文档有未保存的更改，继续操作将丢失这些更改。确定继续吗？").to_string(),
                12.5,
                p.text,
            )];
            let buttons = vec![
                dialog_button(t(lang, "保存").to_string(), "dlg-save".into(), true, hover, pal, move |s| {
                    s.dialog = None;
                    if s.save_index(i) {
                        s.close_now(i);
                    }
                }),
                dialog_button(t(lang, "不保存").to_string(), "dlg-discard".into(), false, hover, pal, move |s| {
                    s.dialog = None;
                    let idx = if i < s.docs.len() { i } else { s.active };
                    s.close_now(idx);
                }),
                dialog_button(t(lang, "取消").to_string(), "dlg-cancel".into(), false, hover, pal, |s| {
                    s.dialog = None
                }),
            ];
            dialog_panel(state.tr("关闭"), 420.0, pal, body, buttons)
        }
        Dialog::ConfirmExit => {
            let body = vec![dialog_text(
                t(lang, "当前文档有未保存的更改，继续操作将丢失这些更改。确定继续吗？").to_string(),
                12.5,
                p.text,
            )];
            let buttons = vec![
                dialog_button(t(lang, "保存").to_string(), "dlg-save".into(), true, hover, pal, |s| {
                    s.dialog = None;
                    let mut ok = true;
                    for i in 0..s.docs.len() {
                        if s.docs[i].is_dirty() && !s.save_index(i) {
                            ok = false;
                            break;
                        }
                    }
                    if ok {
                        push_window_command(WindowCommand::RequestClose);
                    }
                }),
                dialog_button(t(lang, "不保存").to_string(), "dlg-discard".into(), false, hover, pal, |s| {
                    s.dialog = None;
                    push_window_command(WindowCommand::RequestClose);
                }),
                dialog_button(t(lang, "取消").to_string(), "dlg-cancel".into(), false, hover, pal, |s| {
                    s.dialog = None
                }),
            ];
            dialog_panel(state.tr("退出"), 420.0, pal, body, buttons)
        }
        Dialog::PrintPreview => print_preview(state, pal),
        Dialog::PrintSettings => print_settings_dialog(state, pal),
        Dialog::FindBar => dialog_panel("".into(), 300.0, pal, vec![], vec![]),
    }
}

fn page_setup_dialog(state: &State, pal: &Palette) -> AnyView<State> {
    let hover = &state.hover;
    let lang = state.lang;
    let p = *pal;

    let mut size_btns: Vec<AnyView<State>> = Vec::new();
    for k in crate::model::SizeKey::ALL {
        size_btns.push(choice_btn(
            k.label().to_string(),
            format!("ps-size-{}", k.label()),
            state.page.size == k,
            hover,
            pal,
            move |s: &mut State| {
                s.page.size = k;
                s.apply_look();
            },
        ));
    }
    let orient_btns = vec![
        choice_btn(
            t(lang, "纵向").to_string(),
            "ps-portrait".into(),
            !state.page.landscape,
            hover,
            pal,
            |s: &mut State| {
                s.page.landscape = false;
                s.apply_look();
            },
        ),
        choice_btn(
            t(lang, "横向").to_string(),
            "ps-landscape".into(),
            state.page.landscape,
            hover,
            pal,
            |s: &mut State| {
                s.page.landscape = true;
                s.apply_look();
            },
        ),
    ];

    let margin_labels = [t(lang, "上"), t(lang, "下"), t(lang, "左"), t(lang, "右")];
    // Fields order in state: top, right, bottom, left → display top, bottom, left, right.
    let order = [0usize, 2, 3, 1];
    let mut margin_row: Vec<AnyView<State>> = Vec::new();
    for (slot, label) in margin_labels.iter().enumerate() {
        let field = order[slot];
        margin_row.push(any(Padding(
            inset(0.0, 0.0, 10.0, 0.0),
            row()
                .cross_axis(CrossAxisAlignment::Center)
                .gap(5.0)
                .child(any(text(label.to_string()).size(12.0).color(p.muted)))
                .child(any(
                    SizedBox(Some(64.0), Some(30.0)).child(text_input(
                        state.margin_fields[field].clone(),
                        move |s: &mut State, v: String| {
                            s.margin_fields[field] = v;
                        },
                    )),
                )),
        )));
    }

    let body = vec![
        any(row()
            .cross_axis(CrossAxisAlignment::Center)
            .gap(8.0)
            .child(any(text(format!("{}: ", t(lang, "纸张尺寸"))).size(12.0).color(p.muted)))
            .children(size_btns)),
        any(row()
            .cross_axis(CrossAxisAlignment::Center)
            .gap(8.0)
            .child(any(text(format!("{}: ", t(lang, "页面方向"))).size(12.0).color(p.muted)))
            .children(orient_btns)),
        any(row()
            .cross_axis(CrossAxisAlignment::Center)
            .gap(8.0)
            .child(any(text(format!("{}: ", t(lang, "页边距 (mm)"))).size(12.0).color(p.muted)))
            .children(margin_row)),
        dialog_text(
            t(
                lang,
                "页面设置默认作为本机个人偏好保存，不写入 Markdown 文件；不同文档共用同一套页面设置。",
            )
            .to_string(),
            11.0,
            p.muted,
        ),
    ];

    let buttons = vec![
        dialog_button(t(lang, "恢复默认").to_string(), "ps-reset".into(), false, hover, pal, |s| {
            s.reset_page_setup();
        }),
        dialog_button(t(lang, "取消").to_string(), "dlg-cancel".into(), false, hover, pal, |s| {
            s.dialog = None
        }),
        dialog_button(t(lang, "应用").to_string(), "dlg-ok".into(), true, hover, pal, |s| {
            s.apply_page_setup();
            s.dialog = None;
        }),
    ];
    dialog_panel(t(lang, "页面设置").to_string(), 640.0, pal, body, buttons)
}

fn print_check_visual(checked: bool, enabled: bool, pal: &Palette) -> AnyView<State> {
    let p = *pal;
    let bg = if checked {
        if enabled { p.accent } else { p.muted }
    } else {
        p.panel
    };
    let border = if checked {
        bg
    } else if enabled {
        p.muted
    } else {
        p.border
    };
    let mut inside: AnyView<State> = any(SizedBox(Some(0.0), Some(0.0)));
    if checked {
        inside = any(
            frust::icon(icons::CHECK)
                .size(10.0)
                .stroke_width(2.2)
                .color(if enabled { p.accent_fg } else { p.panel }),
        );
    }
    any(
        SizedBox(Some(15.0), Some(15.0)).child(
            container(Align(Alignment::CENTER, inside))
                .fill(bg)
                .radius(2.0)
                .border(border, 1.0),
        ),
    )
}

fn print_radio_visual(selected: bool, enabled: bool, hovered: bool, pal: &Palette) -> AnyView<State> {
    let p = *pal;
    let ring = if selected {
        if enabled { p.accent } else { p.muted }
    } else if hovered && enabled {
        p.accent
    } else if enabled {
        p.muted
    } else {
        p.border
    };
    let dot_color = if enabled { p.accent } else { p.muted };
    let mut inside: AnyView<State> = any(SizedBox(Some(0.0), Some(0.0)));
    if selected {
        inside = any(
            container(SizedBox(Some(5.0), Some(5.0)))
                .fill(dot_color)
                .radius(2.5),
        );
    }
    any(
        SizedBox(Some(15.0), Some(15.0)).child(
            container(Align(Alignment::CENTER, inside))
                .fill(p.panel)
                .radius(7.5)
                .border(ring, 1.2),
        ),
    )
}

fn print_radio_dot(
    selected: bool,
    enabled: bool,
    key: String,
    hover: &Option<String>,
    pal: &Palette,
    on_tap: impl Fn(&mut State) + 'static,
) -> AnyView<State> {
    let hov = is_hover(hover, &key) && enabled;
    let dot = print_radio_visual(selected, enabled, hov, pal);
    let g = GestureDetector(dot).on_tap(move |s: &mut State| {
        if enabled {
            on_tap(s);
        }
    });
    hover_wrap(any(g), key)
}

fn print_radio_row(
    label: &str,
    selected: bool,
    enabled: bool,
    key: String,
    hover: &Option<String>,
    pal: &Palette,
    on_tap: impl Fn(&mut State) + 'static,
) -> AnyView<State> {
    let p = *pal;
    let hov = is_hover(hover, &key) && enabled;
    let dot = print_radio_visual(selected, enabled, hov, pal);
    let fg = if enabled { p.text } else { p.muted };
    let content = row()
        .cross_axis(CrossAxisAlignment::Center)
        .gap(6.0)
        .child(dot)
        .child(any(text(label.to_string()).size(12.5).color(fg)));
    let g = GestureDetector(content).on_tap(move |s: &mut State| {
        if enabled {
            on_tap(s);
        }
    });
    hover_wrap(any(g), key)
}

fn print_check_row(
    label: &str,
    checked: bool,
    enabled: bool,
    key: String,
    _hover: &Option<String>,
    pal: &Palette,
    on_tap: impl Fn(&mut State) + 'static,
) -> AnyView<State> {
    let p = *pal;
    let boxv = print_check_visual(checked, enabled, pal);
    let fg = if enabled { p.text } else { p.muted };
    let content = row()
        .cross_axis(CrossAxisAlignment::Center)
        .gap(6.0)
        .child(boxv)
        .child(any(text(label.to_string()).size(12.5).color(fg)));
    let g = GestureDetector(content).on_tap(move |s: &mut State| {
        if enabled {
            on_tap(s);
        }
    });
    hover_wrap(any(g), key)
}

fn print_small_button(
    label: &str,
    width: f64,
    key: String,
    hover: &Option<String>,
    pal: &Palette,
    on_tap: impl Fn(&mut State) + 'static,
) -> AnyView<State> {
    let p = *pal;
    let hov = is_hover(hover, &key);
    let bg = if hov { p.hover } else { p.panel };
    let body = SizedBox(Some(width), Some(26.0)).child(
        container(Align(
            Alignment::CENTER,
            text(label.to_string()).size(12.0).color(p.text),
        ))
        .fill(bg)
        .radius(4.0)
        .border(p.border, 1.0),
    );
    let g = GestureDetector(body).on_tap(on_tap);
    hover_wrap(any(g), key)
}

fn print_primary_button(
    label: &str,
    width: f64,
    key: String,
    hover: &Option<String>,
    pal: &Palette,
    on_tap: impl Fn(&mut State) + 'static,
) -> AnyView<State> {
    let p = *pal;
    let hov = is_hover(hover, &key);
    let bg = if hov {
        p.accent
    } else {
        p.accent
    };
    let body = SizedBox(Some(width), Some(26.0)).child(
        container(Align(
            Alignment::CENTER,
            text(label.to_string()).size(12.0).color(p.accent_fg),
        ))
        .fill(bg)
        .radius(4.0)
        .border(p.accent, 1.0),
    );
    let g = GestureDetector(body).on_tap(on_tap);
    hover_wrap(any(g), key)
}

fn print_combo(
    value: String,
    width: f64,
    key: String,
    open: bool,
    popup: Popup,
    hover: &Option<String>,
    pal: &Palette,
    menu: Option<AnyView<State>>,
) -> AnyView<State> {
    let p = *pal;
    let hov = is_hover(hover, &key);
    let bg = if hov { p.hover } else { p.panel };
    let border = if open || hov { p.accent } else { p.border };
    let inner = SizedBox(Some(width), Some(26.0)).child(Padding(
        inset(8.0, 0.0, 6.0, 0.0),
        row()
            .cross_axis(CrossAxisAlignment::Center)
            .gap(4.0)
            .child(any(text(value).size(12.5).color(p.text)))
            .flex(1, filler(clear()))
            .child(any(
                frust::icon(icons::CHEVRON_DOWN)
                    .size(11.0)
                    .stroke_width(2.0)
                    .color(p.muted),
            )),
    ));
    let pbtn = popup.clone();
    let pclose = popup.clone();
    let btn = container(
        GestureDetector(inner).on_tap(move |s: &mut State| {
            s.popup = if s.popup == pbtn {
                Popup::None
            } else {
                pbtn.clone()
            };
        }),
    )
    .fill(bg)
    .radius(3.0)
    .border(border, 1.0);
    // Closed combos must not mount an interactive portal: a portal with an
    // outside-tap handler consumes every tap outside its surface even when no
    // menu is open, which would swallow input for the rest of the dialog.
    if !open {
        return hover_wrap(any(btn), key);
    }
    let portal = overlay_portal(btn)
        .overlay(menu)
        .placement(OverlayPlacement::on(OverlaySide::Bottom))
        .on_outside_tap(move |s: &mut State| {
            if s.popup == pclose {
                s.popup = Popup::None;
            }
        })
        .on_escape(|s: &mut State| s.popup = Popup::None);
    hover_wrap(any(portal), key)
}

fn print_combo_item(
    label: String,
    width: f64,
    selected: bool,
    key: String,
    hover: &Option<String>,
    pal: &Palette,
    on_press: impl Fn(&mut State) + 'static,
) -> AnyView<State> {
    let p = *pal;
    let hov = is_hover(hover, &key);
    let bg = if hov { p.hover } else { p.panel };
    let fg = if selected { p.accent } else { p.text };
    let mut content = row()
        .cross_axis(CrossAxisAlignment::Center)
        .gap(6.0)
        .child(any(text(label).size(12.0).color(fg)))
        .flex(1, filler(clear()));
    if selected {
        content = content.child(any(
            frust::icon(icons::CHECK)
                .size(11.0)
                .stroke_width(2.0)
                .color(p.accent),
        ));
    }
    let view = SizedBox(Some(width), Some(24.0)).child(
        GestureDetector(
            container(Padding(inset(6.0, 0.0, 6.0, 0.0), Align(Alignment::new(-1.0, 0.0), content)))
                .fill(bg)
                .radius(3.0),
        )
        .on_tap(move |s: &mut State| {
            s.popup = Popup::None;
            on_press(s);
        }),
    );
    hover_wrap(any(view), key)
}

fn print_text_field(
    value: String,
    placeholder: &str,
    width: f64,
    pal: &Palette,
    on_change: impl Fn(&mut State, String) + 'static,
) -> AnyView<State> {
    let style = frust::authoring::text::TextStyle::new(12.5, pal.text);
    any(SizedBox(Some(width), Some(26.0)).child(
        text_input(value, on_change)
            .placeholder(placeholder.to_string())
            .placeholder_color(pal.muted)
            .text_style(style)
            .padding(8.0, 4.0)
            .corner_radius(3.0)
            .border_width(1.0),
    ))
}

fn collate_illustration(pal: &Palette) -> AnyView<State> {
    let p = *pal;
    let group = |nums: [usize; 3]| -> AnyView<State> {
        let mut boxes: Vec<AnyView<State>> = Vec::new();
        for (i, n) in nums.into_iter().enumerate() {
            let h = 20.0 + i as f64 * 3.0;
            boxes.push(any(
                SizedBox(Some(12.0), Some(h)).child(
                    container(Align(
                        Alignment::CENTER,
                        text(n.to_string()).size(7.5).color(p.muted),
                    ))
                    .fill(p.panel)
                    .radius(1.5)
                    .border(p.muted, 0.8),
                ),
            ));
        }
        any(row()
            .cross_axis(CrossAxisAlignment::Center)
            .gap(1.0)
            .children(boxes))
    };
    let content = row()
        .cross_axis(CrossAxisAlignment::Center)
        .gap(14.0)
        .child(group([1, 2, 3]))
        .child(group([1, 2, 3]));
    any(SizedBox(Some(88.0), Some(28.0)).child(Align(Alignment::CENTER, content)))
}

fn nup_diagram(pal: &Palette) -> AnyView<State> {
    let p = *pal;
    let mut rows: Vec<AnyView<State>> = Vec::new();
    let mut n = 1usize;
    for _r in 0..3 {
        let mut cells: Vec<AnyView<State>> = Vec::new();
        for _c in 0..2 {
            cells.push(any(
                SizedBox(Some(18.0), Some(16.0)).child(
                    container(Align(
                        Alignment::CENTER,
                        text(n.to_string()).size(8.0).color(p.muted),
                    ))
                    .fill(p.panel)
                    .radius(1.5)
                    .border(p.muted, 0.8),
                ),
            ));
            n += 1;
        }
        rows.push(any(row().gap(2.0).children(cells)));
    }
    any(column().gap(2.0).children(rows))
}

fn print_settings_dialog(state: &State, pal: &Palette) -> AnyView<State> {
    let lang = state.lang;
    let p = *pal;
    let hover = state.hover.clone();

    let width = 620.0;
    let inner_w = 588.0;

    // --- Title bar ---------------------------------------------------------
    let close_hover = is_hover(&hover, "pr-close-x");
    let close_bg = if close_hover { p.close_hover } else { clear() };
    let close_fg = if close_hover { p.accent_fg } else { p.text };
    let close_btn = SizedBox(Some(30.0), Some(28.0)).child(
        container(Align(
            Alignment::CENTER,
            frust::icon(icons::X)
                .size(11.5)
                .stroke_width(1.8)
                .color(close_fg),
        ))
        .fill(close_bg)
        .radius(3.0),
    );
    let close_x = GestureDetector(close_btn).on_tap(|s: &mut State| s.cancel_print_settings());
    let close_x = hover_wrap(any(close_x), "pr-close-x".into());
    let title_bar = SizedBox(Some(width), Some(32.0)).child(
        container(Padding(
            inset(14.0, 0.0, 8.0, 0.0),
            row()
                .cross_axis(CrossAxisAlignment::Center)
                .child(any(
                    text(t(lang, "打印").to_string())
                        .size(12.5)
                        .color(p.text),
                ))
                .flex(1, filler(clear()))
                .child(close_x),
        ))
        .fill(p.bg),
    );

    // --- Printer section ---------------------------------------------------
    let printer_value = if state.print_printer.trim().is_empty() {
        t(lang, "未找到打印机").to_string()
    } else {
        state.print_printer.clone()
    };
    let printer_open = state.popup == Popup::PrintPrinter;
    let printer_menu: Option<AnyView<State>> = if printer_open {
        let mut items: Vec<AnyView<State>> = Vec::new();
        if state.printers.is_empty() {
            items.push(any(SizedBox(Some(392.0), Some(24.0)).child(Align(
                Alignment::new(-1.0, 0.0),
                Padding(
                    inset(6.0, 0.0, 6.0, 0.0),
                    text(t(lang, "未找到打印机").to_string())
                        .size(12.0)
                        .color(p.muted),
                ),
            ))));
        }
        for (i, name) in state.printers.iter().enumerate() {
            let nm = name.clone();
            items.push(print_combo_item(
                name.clone(),
                392.0,
                state.print_printer == *name,
                format!("pr-printer-{i}"),
                &hover,
                pal,
                move |s| s.select_print_printer(nm.clone()),
            ));
        }
        Some(menu_panel(items, pal, 402.0))
    } else {
        None
    };
    let printer_combo = print_combo(
        printer_value,
        402.0,
        "pr-printer".into(),
        printer_open,
        Popup::PrintPrinter,
        &hover,
        pal,
        printer_menu,
    );

    let props_btn = print_small_button(
        "属性(P)...",
        102.0,
        "pr-props".into(),
        &hover,
        pal,
        |s: &mut State| s.open_printer_properties(),
    );

    let name_row = SizedBox(Some(inner_w), Some(26.0)).child(
        row()
            .cross_axis(CrossAxisAlignment::Center)
            .gap(0.0)
            .child(any(
                SizedBox(Some(76.0), Some(25.0)).child(Align(
                    Alignment::new(-1.0, 0.0),
                    text("名称(M)".to_string()).size(12.5).color(p.text),
                )),
            ))
            .child(printer_combo)
            .flex(1, filler(clear()))
            .child(props_btn),
    );

    let info_line = |label: &str, value: String| -> AnyView<State> {
        any(SizedBox(Some(25.0), Some(25.0)).child(
            row()
                .cross_axis(CrossAxisAlignment::Center)
                .child(any(
                    SizedBox(Some(76.0), Some(25.0)).child(Align(
                        Alignment::new(-1.0, 0.0),
                        text(label.to_string()).size(12.5).color(p.text),
                    )),
                ))
                .child(any(
                    SizedBox(Some(370.0), Some(25.0)).child(Align(
                        Alignment::new(-1.0, 0.0),
                        text(value).size(12.5).color(p.text),
                    )),
                )),
        ))
    };
    let info_col = column()
        .cross_axis(CrossAxisAlignment::Start)
        .child(info_line("状态:", state.print_status.clone()))
        .child(info_line("类型:", state.print_driver.clone()))
        .child(info_line("位置:", state.print_location.clone()))
        .child(info_line("备注:", state.print_comment.clone()));

    let checks_col = column()
        .cross_axis(CrossAxisAlignment::Start)
        .child(print_check_row(
            "反片打印(I)",
            state.print_mirror,
            true,
            "pr-mirror".into(),
            &hover,
            pal,
            |s| s.print_mirror = !s.print_mirror,
        ))
        .child(print_check_row(
            "打印到文件(L)",
            state.print_to_file,
            true,
            "pr-tofile".into(),
            &hover,
            pal,
            |s| s.print_to_file = !s.print_to_file,
        ))
        .child(print_check_row(
            "双面打印(X)",
            state.print_duplex,
            true,
            "pr-duplex".into(),
            &hover,
            pal,
            |s| s.print_duplex = !s.print_duplex,
        ));

    let info_row = SizedBox(Some(inner_w), Some(100.0)).child(
        row()
            .cross_axis(CrossAxisAlignment::Start)
            .gap(0.0)
            .child(info_col)
            .flex(1, filler(clear()))
            .child(checks_col),
    );

    let paper_value = match state.print_paper_source {
        0 => "使用打印机设置".to_string(),
        idx => state
            .print_paper_sources
            .get(idx - 1)
            .map(|(name, _)| name.clone())
            .unwrap_or_else(|| "使用打印机设置".to_string()),
    };
    let paper_open = state.popup == Popup::PrintPaperSource;
    let paper_menu: Option<AnyView<State>> = if paper_open {
        let mut items: Vec<AnyView<State>> = Vec::new();
        items.push(print_combo_item(
            "使用打印机设置".to_string(),
            162.0,
            state.print_paper_source == 0,
            "pr-paper-0".into(),
            &hover,
            pal,
            |s| {
                s.print_paper_source = 0;
                s.print_error.clear();
            },
        ));
        for (i, (name, _)) in state.print_paper_sources.iter().enumerate() {
            items.push(print_combo_item(
                name.clone(),
                162.0,
                state.print_paper_source == i + 1,
                format!("pr-paper-{}", i + 1),
                &hover,
                pal,
                move |s| {
                    s.print_paper_source = i + 1;
                    s.print_error.clear();
                },
            ));
        }
        Some(menu_panel(items, pal, 173.0))
    } else {
        None
    };
    let paper_combo = print_combo(
        paper_value,
        173.0,
        "pr-paper".into(),
        paper_open,
        Popup::PrintPaperSource,
        &hover,
        pal,
        paper_menu,
    );
    let paper_row = SizedBox(Some(inner_w), Some(26.0)).child(
        row()
            .cross_axis(CrossAxisAlignment::Center)
            .child(any(
                SizedBox(Some(76.0), Some(25.0)).child(Align(
                    Alignment::new(-1.0, 0.0),
                    text("纸张来源(S)".to_string()).size(12.5).color(p.text),
                )),
            ))
            .child(paper_combo),
    );

    let printer_section = column()
        .cross_axis(CrossAxisAlignment::Start)
        .child(any(Padding(
            inset(0.0, 0.0, 0.0, 7.0),
            text(t(lang, "打印机").to_string())
                .size(13.5)
                .color(p.text)
                .weight(FontWeight::SEMI_BOLD),
        )))
        .child(any(name_row))
        .child(any(Padding(inset(0.0, 3.0, 0.0, 2.0), info_row)))
        .child(any(paper_row));

    // --- Lower two-column area --------------------------------------------
    let left_w = 320.0;
    let right_w = 254.0;

    // 打印范围
    let mode_all = state.print_range_mode == PrintRangeMode::All;
    let mode_current = state.print_range_mode == PrintRangeMode::Current;
    let mode_pages = state.print_range_mode == PrintRangeMode::Pages;
    let mode_custom = state.print_range_mode == PrintRangeMode::Custom;

    let range_all = print_radio_row(
        "全部(A)",
        mode_all,
        true,
        "pr-range-all".into(),
        &hover,
        pal,
        |s| {
            s.print_range_mode = PrintRangeMode::All;
            s.print_error.clear();
        },
    );
    let range_current = print_radio_row(
        "当前页(U)",
        mode_current,
        true,
        "pr-range-current".into(),
        &hover,
        pal,
        |s| {
            s.print_range_mode = PrintRangeMode::Current;
            s.print_error.clear();
        },
    );

    let range_pages = SizedBox(Some(left_w), Some(26.0)).child(
        row()
            .cross_axis(CrossAxisAlignment::Center)
            .gap(5.0)
            .child(print_radio_dot(
                mode_pages,
                true,
                "pr-range-pages-dot".into(),
                &hover,
                pal,
                |s| {
                    s.print_range_mode = PrintRangeMode::Pages;
                    s.print_error.clear();
                },
            ))
            .child(any(
                GestureDetector(SizedBox(Some(74.0), Some(25.0)).child(Align(
                    Alignment::new(-1.0, 0.0),
                    text("页面范围(V)".to_string()).size(12.3).color(p.text),
                )))
                .on_tap(|s: &mut State| {
                    s.print_range_mode = PrintRangeMode::Pages;
                    s.print_error.clear();
                }),
            ))
            .child(any(print_text_field(
                state.print_range.clone(),
                "输入1,3,5-12",
                178.0,
                pal,
                |s: &mut State, v: String| {
                    s.print_range = v;
                    if !s.print_range.trim().is_empty() {
                        s.print_range_mode = PrintRangeMode::Pages;
                    }
                    s.print_error.clear();
                },
            ))),
    );

    let range_custom = SizedBox(Some(left_w), Some(26.0)).child(
        row()
            .cross_axis(CrossAxisAlignment::Center)
            .gap(5.0)
            .child(print_radio_dot(
                mode_custom,
                true,
                "pr-range-custom-dot".into(),
                &hover,
                pal,
                |s| {
                    s.print_range_mode = PrintRangeMode::Custom;
                    s.print_error.clear();
                },
            ))
            .child(any(
                GestureDetector(SizedBox(Some(74.0), Some(25.0)).child(Align(
                    Alignment::new(-1.0, 0.0),
                    text("页码范围(G)".to_string()).size(12.3).color(p.text),
                )))
                .on_tap(|s: &mut State| {
                    s.print_range_mode = PrintRangeMode::Custom;
                    s.print_error.clear();
                }),
            ))
            .child(any(print_text_field(
                state.print_custom_range.clone(),
                "输入1,3,5-12或s2p1",
                178.0,
                pal,
                |s: &mut State, v: String| {
                    s.print_custom_range = v;
                    if !s.print_custom_range.trim().is_empty() {
                        s.print_range_mode = PrintRangeMode::Custom;
                    }
                    s.print_error.clear();
                },
            )))
            .child(any({
                let hov = is_hover(&hover, "pr-range-help");
                let help_btn = SizedBox(Some(15.0), Some(15.0)).child(
                    container(Align(
                        Alignment::CENTER,
                        text("?".to_string()).size(9.5).color(if hov { p.accent } else { p.muted }),
                    ))
                    .fill(clear())
                    .radius(7.5)
                    .border(if hov { p.accent } else { p.muted }, 1.0),
                );
                let g = GestureDetector(help_btn).on_tap(|s: &mut State| {
                    s.message = "页码范围示例：1,3,5-12 或 s2p1（第 2 节第 1 页）".to_string();
                });
                hover_wrap(any(g), "pr-range-help".into())
            })),
    );

    let range_selection = print_radio_row(
        "所选内容(E)",
        false,
        false,
        "pr-range-selection".into(),
        &hover,
        pal,
        |_| {},
    );

    let what_labels = ["范围中所有页面", "范围中奇数页", "范围中偶数页"];
    let what_value = what_labels
        .get(state.print_print_what as usize)
        .copied()
        .unwrap_or("范围中所有页面")
        .to_string();
    let what_open = state.popup == Popup::PrintWhat;
    let what_menu: Option<AnyView<State>> = if what_open {
        let mut items: Vec<AnyView<State>> = Vec::new();
        for (i, label) in what_labels.iter().enumerate() {
            items.push(print_combo_item(
                label.to_string(),
                186.0,
                state.print_print_what as usize == i,
                format!("pr-what-{i}"),
                &hover,
                pal,
                move |s| {
                    s.print_print_what = i as u8;
                    s.print_error.clear();
                },
            ));
        }
        Some(menu_panel(items, pal, 196.0))
    } else {
        None
    };
    let what_combo = print_combo(
        what_value,
        196.0,
        "pr-what".into(),
        what_open,
        Popup::PrintWhat,
        &hover,
        pal,
        what_menu,
    );
    let what_row = SizedBox(Some(left_w), Some(26.0)).child(
        row()
            .cross_axis(CrossAxisAlignment::Center)
            .child(any(
                SizedBox(Some(69.0), Some(25.0)).child(Align(
                    Alignment::new(-1.0, 0.0),
                    text("打印(N)".to_string()).size(12.5).color(p.text),
                )),
            ))
            .child(what_combo),
    );

    // 并打顺序 (disabled when 1 page per sheet, like the classic dialog)
    let order_enabled = state.print_per_sheet > 1;
    let order_col = column()
        .cross_axis(CrossAxisAlignment::Start)
        .child(any(SizedBox(Some(92.0), Some(25.0)).child(print_radio_row(
            "从左到右(F)",
            state.print_order == 0,
            order_enabled,
            "pr-order-ltr".into(),
            &hover,
            pal,
            |s| s.print_order = 0,
        ))))
        .child(any(SizedBox(Some(92.0), Some(25.0)).child(print_radio_row(
            "从上到下(B)",
            state.print_order == 1,
            order_enabled,
            "pr-order-ttb".into(),
            &hover,
            pal,
            |s| s.print_order = 1,
        ))))
        .child(any(SizedBox(Some(92.0), Some(25.0)).child(print_radio_row(
            "重复(R)",
            state.print_order == 2,
            order_enabled,
            "pr-order-repeat".into(),
            &hover,
            pal,
            |s| s.print_order = 2,
        ))));
    let order_row = row()
        .cross_axis(CrossAxisAlignment::Start)
        .gap(0.0)
        .child(any(order_col))
        .child(any(Padding(inset(4.0, 2.0, 0.0, 0.0), nup_diagram(pal))));

    let left_col = column()
        .cross_axis(CrossAxisAlignment::Start)
        .child(any(text(t(lang, "打印范围").to_string())
            .size(13.5)
            .color(p.text)
            .weight(FontWeight::SEMI_BOLD)))
        .child(any(SizedBox(Some(left_w), Some(25.0)).child(Align(
            Alignment::new(-1.0, 0.0),
            range_all,
        ))))
        .child(any(SizedBox(Some(left_w), Some(25.0)).child(Align(
            Alignment::new(-1.0, 0.0),
            range_current,
        ))))
        .child(any(range_pages))
        .child(any(range_custom))
        .child(any(SizedBox(Some(left_w), Some(25.0)).child(Align(
            Alignment::new(-1.0, 0.0),
            range_selection,
        ))))
        .child(any(Padding(inset(0.0, 7.0, 0.0, 7.0), what_row)))
        .child(any(text(t(lang, "并打顺序").to_string())
            .size(13.5)
            .color(if order_enabled { p.text } else { p.muted })
            .weight(FontWeight::SEMI_BOLD)))
        .child(any(Padding(inset(0.0, 3.0, 0.0, 0.0), order_row)));

    // 副本
    let copies_value = state.print_copies.clone();
    let spin_up = GestureDetector(SizedBox(Some(22.0), Some(12.5)).child(Align(
        Alignment::CENTER,
        frust::icon(icons::CHEVRON_UP)
            .size(8.0)
            .stroke_width(1.8)
            .color(p.muted),
    )))
    .on_tap(|s: &mut State| {
        let n = s.print_copies.trim().parse::<u32>().unwrap_or(1);
        s.print_copies = (n.saturating_add(1)).min(99).to_string();
        s.print_error.clear();
    });
    let spin_down = GestureDetector(SizedBox(Some(22.0), Some(12.5)).child(Align(
        Alignment::CENTER,
        frust::icon(icons::CHEVRON_DOWN)
            .size(8.0)
            .stroke_width(1.8)
            .color(p.muted),
    )))
    .on_tap(|s: &mut State| {
        let n = s.print_copies.trim().parse::<u32>().unwrap_or(1);
        s.print_copies = n.saturating_sub(1).max(1).to_string();
        s.print_error.clear();
    });
    let spinner = SizedBox(Some(72.0), Some(26.0)).child(
        container(
            row()
                .cross_axis(CrossAxisAlignment::Stretch)
                .child(any(
                    SizedBox(Some(46.0), Some(24.0)).child(
                        text_input(copies_value, |s: &mut State, v: String| {
                            s.print_copies = v;
                            s.print_error.clear();
                        })
                        .text_style(frust::authoring::text::TextStyle::new(12.5, p.text))
                        .padding(6.0, 3.0)
                        .corner_radius(2.0)
                        .border_width(0.0),
                    ),
                ))
                .child(any(
                    SizedBox(Some(22.0), Some(24.0)).child(
                        column()
                            .cross_axis(CrossAxisAlignment::Stretch)
                            .child(any(spin_up))
                            .child(any(spin_down)),
                    ),
                )),
        )
        .fill(p.panel)
        .radius(3.0)
        .border(p.border, 1.0),
    );
    let copies_row = SizedBox(Some(right_w), Some(26.0)).child(
        row()
            .cross_axis(CrossAxisAlignment::Center)
            .child(any(
                SizedBox(Some(51.0), Some(25.0)).child(Align(
                    Alignment::new(-1.0, 0.0),
                    text("份数(C)".to_string()).size(12.5).color(p.text),
                )),
            ))
            .child(spinner)
            .child(any(Padding(inset(8.0, 0.0, 0.0, 0.0), collate_illustration(pal)))),
    );

    let collate_row = print_check_row(
        "逐份打印(T)",
        state.print_collate,
        true,
        "pr-collate".into(),
        &hover,
        pal,
        |s| s.print_collate = !s.print_collate,
    );

    // 并打和缩放
    let nup_labels = [1usize, 2, 4, 6, 8, 16];
    let nup_value = format!("{} 版", state.print_per_sheet);
    let nup_open = state.popup == Popup::PrintNup;
    let nup_menu: Option<AnyView<State>> = if nup_open {
        let mut items: Vec<AnyView<State>> = Vec::new();
        for (i, n) in nup_labels.iter().enumerate() {
            let n = *n;
            items.push(print_combo_item(
                format!("{} 版", n),
                150.0,
                state.print_per_sheet == n,
                format!("pr-nup-{i}"),
                &hover,
                pal,
                move |s| {
                    s.print_per_sheet = n;
                    if n <= 1 {
                        s.print_separator = false;
                    }
                    s.print_error.clear();
                },
            ));
        }
        Some(menu_panel(items, pal, 160.0))
    } else {
        None
    };
    let nup_combo = print_combo(
        nup_value,
        160.0,
        "pr-nup".into(),
        nup_open,
        Popup::PrintNup,
        &hover,
        pal,
        nup_menu,
    );
    let nup_row = SizedBox(Some(right_w), Some(26.0)).child(
        row()
            .cross_axis(CrossAxisAlignment::Center)
            .child(any(
                SizedBox(Some(86.0), Some(25.0)).child(Align(
                    Alignment::new(-1.0, 0.0),
                    text("每页的版数(H)".to_string()).size(12.5).color(p.text),
                )),
            ))
            .child(nup_combo),
    );

    let scale_value = if state.print_fit_to_page {
        "按纸型缩放"
    } else {
        "无缩放"
    }
    .to_string();
    let scale_open = state.popup == Popup::PrintScale;
    let scale_menu: Option<AnyView<State>> = if scale_open {
        let mut items: Vec<AnyView<State>> = Vec::new();
        for (i, label) in ["无缩放", "按纸型缩放"].iter().enumerate() {
            items.push(print_combo_item(
                label.to_string(),
                150.0,
                state.print_fit_to_page == (i == 1),
                format!("pr-scale-{i}"),
                &hover,
                pal,
                move |s| {
                    s.print_fit_to_page = i == 1;
                    s.print_error.clear();
                },
            ));
        }
        Some(menu_panel(items, pal, 160.0))
    } else {
        None
    };
    let scale_combo = print_combo(
        scale_value,
        160.0,
        "pr-scale".into(),
        scale_open,
        Popup::PrintScale,
        &hover,
        pal,
        scale_menu,
    );
    let scale_row = SizedBox(Some(right_w), Some(26.0)).child(
        row()
            .cross_axis(CrossAxisAlignment::Center)
            .child(any(
                SizedBox(Some(86.0), Some(25.0)).child(Align(
                    Alignment::new(-1.0, 0.0),
                    text("按纸型缩放(Z)".to_string()).size(12.5).color(p.text),
                )),
            ))
            .child(scale_combo),
    );

    let separator_enabled = state.print_per_sheet > 1;
    let separator_row = print_check_row(
        "并打时绘制分隔线(D)",
        state.print_separator && separator_enabled,
        separator_enabled,
        "pr-separator".into(),
        &hover,
        pal,
        |s| {
            if s.print_per_sheet > 1 {
                s.print_separator = !s.print_separator;
            }
        },
    );

    let right_col = column()
        .cross_axis(CrossAxisAlignment::Start)
        .child(any(text(t(lang, "副本").to_string())
            .size(13.5)
            .color(p.text)
            .weight(FontWeight::SEMI_BOLD)))
        .child(any(Padding(inset(0.0, 4.0, 0.0, 0.0), copies_row)))
        .child(any(Padding(inset(0.0, 10.0, 0.0, 0.0), collate_row)))
        .child(any(Padding(inset(0.0, 28.0, 0.0, 0.0), text(t(lang, "并打和缩放").to_string())
            .size(13.5)
            .color(p.text)
            .weight(FontWeight::SEMI_BOLD))))
        .child(any(Padding(inset(0.0, 5.0, 0.0, 0.0), nup_row)))
        .child(any(Padding(inset(0.0, 8.0, 0.0, 0.0), scale_row)))
        .child(any(Padding(inset(0.0, 4.0, 0.0, 0.0), separator_row)));

    let lower = SizedBox(Some(inner_w), None).child(
        row()
            .cross_axis(CrossAxisAlignment::Start)
            .gap(14.0)
            .child(any(SizedBox(Some(left_w), None).child(left_col)))
            .child(any(SizedBox(Some(right_w), None).child(right_col))),
    );

    // --- Bottom buttons ----------------------------------------------------
    let proof_btn = print_small_button(
        t(lang, "校对").to_string().as_str(),
        75.0,
        "pr-proof".into(),
        &hover,
        pal,
        |s| s.open_print_preview(),
    );
    let options_btn = print_small_button(
        t(lang, "选项(O)...").to_string().as_str(),
        84.0,
        "pr-options".into(),
        &hover,
        pal,
        |s| s.open_insert(Dialog::PageSetup),
    );
    let print_btn = print_primary_button(
        t(lang, "打印").to_string().as_str(),
        75.0,
        "pr-print".into(),
        &hover,
        pal,
        |s| s.confirm_print(),
    );
    let close_btn = print_small_button(
        t(lang, "关闭").to_string().as_str(),
        75.0,
        "pr-close".into(),
        &hover,
        pal,
        |s| s.cancel_print_settings(),
    );
    let buttons_row = SizedBox(Some(inner_w), Some(26.0)).child(
        row()
            .cross_axis(CrossAxisAlignment::Center)
            .gap(8.0)
            .child(proof_btn)
            .child(options_btn)
            .flex(1, filler(clear()))
            .child(print_btn)
            .child(close_btn),
    );

    let mut content_col = column()
        .cross_axis(CrossAxisAlignment::Start)
        .child(any(printer_section))
        .child(any(Padding(inset(0.0, 14.0, 0.0, 0.0), lower)));
    if !state.print_error.is_empty() {
        content_col = content_col.child(any(Padding(
            inset(0.0, 6.0, 0.0, 0.0),
            text(state.print_error.clone())
                .size(12.0)
                .color(p.danger),
        )));
    }
    content_col = content_col.child(any(Padding(
        inset(0.0, 30.0, 0.0, 0.0),
        buttons_row,
    )));

    let card = column()
        .cross_axis(CrossAxisAlignment::Start)
        .child(any(title_bar))
        .child(any(Padding(
            inset(16.0, 8.0, 16.0, 12.0),
            SizedBox(Some(inner_w), None).child(content_col),
        )));

    any(Align(
        Alignment::CENTER,
        container(card)
            .fill(p.bg)
            .radius(3.0)
            .border(p.border, 1.0),
    ))
}

fn print_preview(state: &State, pal: &Palette) -> AnyView<State> {
    let lang = state.lang;
    let p = *pal;
    let title = format!("{} — {}", t(lang, "打印预览标题"), state.doc().title(lang));
    let preview: AnyView<State> = match state.print.as_ref() {
        Some(ed) => any(
            markdown_editor(ed)
                .toolbar(false)
                .status_bar(false)
                .context_menu(false)
                .view(|s: &mut State, action| {
                    if let Some(pr) = s.print.as_mut() {
                        let _ = pr.update(action);
                    }
                }),
        ),
        None => filler(p.bg),
    };
    let header = row()
        .cross_axis(CrossAxisAlignment::Center)
        .child(any(text(title).size(14.0).color(p.text).weight(FontWeight::SEMI_BOLD)))
        .flex(1, filler(p.paper))
        .child(any(
            Padding(
                inset(0.0, 0.0, 8.0, 0.0),
                container(
                    GestureDetector(Padding(
                        inset(14.0, 6.0, 14.0, 6.0),
                        text(t(lang, "打印").to_string()).size(12.5).color(p.accent_fg),
                    ))
                    .on_tap(|s: &mut State| s.print_doc()),
                )
                .fill(p.accent)
                .radius(4.0),
            ),
        ))
        .child(any(container(
            GestureDetector(Padding(
                inset(14.0, 6.0, 14.0, 6.0),
                text(t(lang, "关闭").to_string()).size(12.5).color(p.text),
            ))
            .on_tap(|s: &mut State| {
                s.dialog = None;
                s.print = None;
            }),
        )
        .radius(4.0)
        .border(p.border, 1.0)));

    let panel = column()
        .child(any(Padding(inset(14.0, 10.0, 14.0, 10.0), header)))
        .child(any(SizedBox(None, Some(1.0)).child(
            colored_box::<State>().fill(p.border).expand(),
        )))
        .child(any(
            SizedBox(Some(900.0), Some(600.0)).child(container(preview).fill(p.bg)),
        ));

    any(Align(
        Alignment::CENTER,
        SizedBox(
            Some(900.0),
            None,
        )
        .child(
            container(panel)
                .fill(p.paper)
                .radius(8.0)
                .border(p.border, 1.0),
        ),
    ))
}

// Keep imports used even when features are trimmed.
#[allow(dead_code)]
fn _touch(_: PasteMode, _: theme::Palette) {
    let _ = theme::palette(Appearance::Light);
}