//! DocLite — Word-style Markdown editor on FrustUI, rebuilt against the
//! DocLite 0.47 (Electron) interface and feature set.
//!
//! `frust-ui` draws the shell (title bar with document tabs, ribbon, find
//! bar, status bar, dialogs); the editable paper is `frust-markdown-editor`;
//! Mermaid diagrams and LaTeX formulas are `BlockRenderer`s built on
//! `mermaid-rust` and [`crate::formula`].

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant};

use frust::Component;

use crate::i18n::{Lang, detect_lang, t};
use crate::model::{Dialog, Doc, DocMode, PageSetup, PasteMode, Popup, PrintRangeMode, Tab};
use crate::theme::Appearance;

/// Divider ratio limits (percent of the workspace given to the primary pane),
/// as in 0.47 (`clampSplit`).
pub const MIN_SPLIT: f32 = 28.0;
pub const MAX_SPLIT: f32 = 72.0;
pub const DEFAULT_SPLIT: f32 = 50.0;
pub const DEFAULT_COMPARE_SPLIT: f32 = 46.0;

pub const ZOOM_MIN: f32 = 0.5;
pub const ZOOM_MAX: f32 = 2.5;
pub const ZOOM_STEP: f32 = 0.05;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SplitAxis {
    Vertical,
    Horizontal,
}

impl SplitAxis {
    pub fn label(self, lang: Lang) -> &'static str {
        match self {
            SplitAxis::Vertical => t(lang, "垂直"),
            SplitAxis::Horizontal => t(lang, "水平"),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum CompareSide {
    Source,
    Render,
}

pub const APP_VERSION: &str = "0.55.1-f";

pub const SAMPLE_DOC: &str = r#"
# 欢迎使用小文 Doc Lite
这是一款 **轻量、专注、Word 风格** 的 Markdown 编辑器。双击文字即可就地修改，选中文字后用功能区排版。
## 快速体验
- 标题：样式库切换 正文 / 标题 1–6
- 列表：项目符号、编号，Tab 多级缩进
- 对齐：左 / 居中 / 右 / 两端
- 表格：插入菜单中选择行列与样式，光标在表格内会出现“表格工具”
- 上下标：选中文字后点“上标 / 下标”，或直接输入 x^2^、H~2~O
- 公式：支持行内 $E = mc^2$，也支持独立成行的公式块
- 绘图：插入 Mermaid 代码块，渲染模式会直接显示图形
> 文字修改只改变内容；Markdown 语法字符会自动转义，未修改的块保持原文不变。
<!-- align:center -->
这一段演示段落居中。
| 功能 | 状态 | 说明 |
| --- | :---: | --- |
| 渲染与改字 | 已完成 | 双击块内编辑 |
| 标题 / 列表 | 已完成 | Word 式入口 |
| 表格 | 已完成 | GFM 表格 |
## 公式与上下标
质能方程：$E = mc^2$。水分子的化学式是 H~2~O，平方可以写成 x^2^。
$$
\int_{a}^{b} f(x)\,dx = F(b) - F(a)
$$
## Mermaid 绘图
~~~mermaid
graph TD
  A[打开文档] --> B{内容是否完成?}
  B -->|是| C[插入 Mermaid]
  B -->|否| D[继续编辑]
  C --> E[阅读 / 导出]
~~~
~~~ts
// 示例代码块
const editor = 'Doc Lite';
~~~
"#;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ExportKind {
    Docx,
    Doc,
    Wps,
    Pdf,
    Txt,
    Html,
}

pub struct FindState {
    pub open: bool,
    pub query: String,
    pub replace: String,
    pub case_sensitive: bool,
    pub whole_word: bool,
    pub index: usize,
}

impl Default for FindState {
    fn default() -> Self {
        Self {
            open: false,
            query: String::new(),
            replace: String::new(),
            case_sensitive: false,
            whole_word: false,
            index: 0,
        }
    }
}

/// An in-progress ribbon-group width drag.
pub struct RibbonResize {
    pub group: String,
    pub width: f64,
}

pub const RIBBON_GROUP_MIN_WIDTH: f64 = 64.0;
/// Height of the ribbon button area (without the optional group caption strip).
pub const RIBBON_CONTENT_HEIGHT: f64 = 63.0;
/// Height of the group-caption strip shown when "显示功能分组名" is enabled.
pub const RIBBON_CAPTION_HEIGHT: f64 = 15.0;

/// Display options configured from the ribbon's right-click menu (0.47
/// `RibbonViewOptions`): command labels, group captions, centring, auto-hide,
/// pin, layout density and group ordering. All fields are saved automatically.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct RibbonOptions {
    pub show_labels: bool,
    pub show_group_labels: bool,
    pub center: bool,
    pub auto_hide: bool,
    pub pinned: bool,
    pub compact: bool,
    pub two_row: bool,
    pub order: usize,
}

impl Default for RibbonOptions {
    fn default() -> Self {
        // Matches the 0.47 reference screenshot: icon-only compact ribbon with
        // no group captions, standard layout and default group order.
        Self {
            show_labels: false,
            show_group_labels: false,
            center: false,
            auto_hide: false,
            pinned: false,
            compact: false,
            two_row: false,
            order: 0,
        }
    }
}

fn prefs_path() -> PathBuf {
    let base = std::env::var_os("APPDATA")
        .or_else(|| std::env::var_os("LOCALAPPDATA"))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    base.join("DocLite").join("prefs.txt")
}

struct Prefs {
    collapsed: bool,
    widths: HashMap<String, f64>,
    options: RibbonOptions,
}

fn load_prefs() -> Prefs {
    let mut collapsed = false;
    let mut widths: HashMap<String, f64> = HashMap::new();
    let mut options = RibbonOptions::default();
    let Ok(text) = std::fs::read_to_string(prefs_path()) else {
        return Prefs {
            collapsed,
            widths,
            options,
        };
    };
    for line in text.lines() {
        if let Some(v) = line.strip_prefix("ribbon_collapsed=") {
            collapsed = v.trim() == "1";
        } else if let Some(rest) = line.strip_prefix("group_width=")
            && let Some((name, w)) = rest.split_once('\t')
            && let Ok(w) = w.trim().parse::<f64>()
            && w.is_finite()
        {
            widths.insert(name.to_string(), w.max(RIBBON_GROUP_MIN_WIDTH));
        } else if let Some(v) = line.strip_prefix("ribbon_") {
            let flag = v.trim().ends_with('=')
                || v.rsplit('=').next().map(|s| s.trim()) == Some("1");
            if let Some((key, _)) = v.split_once('=') {
                match key {
                    "show_labels" => options.show_labels = flag,
                    "show_group_labels" => options.show_group_labels = flag,
                    "center" => options.center = flag,
                    "auto_hide" => options.auto_hide = flag,
                    "pinned" => options.pinned = flag,
                    "compact" => options.compact = flag,
                    "two_row" => options.two_row = flag,
                    "order" => options.order = v.split_once('=').and_then(|(_, n)| n.trim().parse().ok()).unwrap_or(0),
                    _ => {}
                }
            }
        }
    }
    Prefs {
        collapsed,
        widths,
        options,
    }
}

pub struct State {
    pub docs: Vec<Doc>,
    pub active: usize,
    /// Document ids selected with Ctrl+click on the tab strip (at most the
    /// last two clicked, oldest first). Cleared by a plain tab click.
    pub tab_selection: Vec<u64>,
    pub untitled_seq: usize,
    pub tab: Tab,
    pub appearance: Appearance,
    pub lang: Lang,
    pub page: PageSetup,
    pub paginated: bool,
    pub popup: Popup,
    /// Document id whose tab context menu is open.
    pub tab_menu: Option<u64>,
    pub dialog: Option<Dialog>,
    pub hover: Option<String>,
    pub message: String,
    pub find: FindState,
    pub input1: String,
    pub input2: String,
    pub grid_pick: (usize, usize),
    pub ribbon_collapsed: bool,
    /// User-dragged ribbon group widths (keyed by group name, shared across
    /// tabs) and the natural widths measured by the latest layout.
    pub ribbon_group_widths: HashMap<String, f64>,
    pub ribbon_group_natural: Rc<RefCell<HashMap<String, f64>>>,
    /// Minimum usable width for each group (computed by the adaptive flow
    /// layout, e.g. the width needed to keep at most two rows).
    pub ribbon_group_min: Rc<RefCell<HashMap<String, f64>>>,
    pub ribbon_resize: Option<RibbonResize>,
    pub ribbon_options: RibbonOptions,
    /// Window-space position of the open ribbon context menu.
    pub ribbon_menu: Option<(f64, f64)>,
    pub ribbon_last_tab_click: Option<(Tab, Instant)>,
    pub print: Option<frust_markdown_editor::EditorState>,
    // -- in-app print settings dialog ----------------------------------------
    pub printers: Vec<String>,
    pub print_default: String,
    pub print_printer: String,
    pub print_copies: String,
    pub print_range: String,
    pub print_error: String,
    pub print_page_count: usize,
    pub print_from_preview: bool,
    pub print_range_mode: PrintRangeMode,
    pub print_custom_range: String,
    pub print_current_page: usize,
    pub print_status: String,
    pub print_driver: String,
    pub print_port: String,
    pub print_location: String,
    pub print_comment: String,
    pub print_paper_sources: Vec<(String, u16)>,
    pub print_paper_source: usize,
    pub print_mirror: bool,
    pub print_to_file: bool,
    pub print_duplex: bool,
    pub print_duplex_capable: bool,
    pub print_collate: bool,
    pub print_order: u8,
    pub print_per_sheet: usize,
    pub print_separator: bool,
    pub print_fit_to_page: bool,
    pub print_print_what: u8,
    pub margin_fields: [String; 4],
    pub paste_mode: crate::model::PasteMode,
    /// The caret was inside a table during the previous frame (drives the
    /// contextual "表格工具" ribbon tab).
    pub was_in_table: bool,

    // -- 0.47 split / compare / paste details ---------------------------------
    /// View mode is global (0.47): switching tabs keeps the current mode.
    pub view_mode: DocMode,
    /// Non-compare split view: whether the secondary pane is shown.
    pub split_open: bool,
    /// Shared split axis for the non-compare split and the compare view.
    pub split_axis: SplitAxis,
    /// Primary pane share (percent, 28–72) of the non-compare split.
    pub split_ratio: f32,
    /// Primary pane share (percent, 28–72) of the compare view.
    pub compare_split: f32,
    /// Compare view: keep both panes scrolled together.
    pub sync_scroll: bool,
    /// Compare view: block-level diff highlighting (panes read-only).
    pub diff_mode: bool,
    /// Compare view right pane target; `None` follows the active document.
    pub compare_target: Option<u64>,
    /// Which compare pane the ribbon / Ctrl+wheel zoom acts on.
    pub compare_side: CompareSide,
    /// Independent compare-pane zooms.
    pub compare_source_zoom: f32,
    pub compare_render_zoom: f32,
    /// The divider is being dragged right now.
    pub divider_active: bool,
    /// Scroll controllers for the diff lists (kept for sync scrolling).
    pub diff_left: frust::ScrollController,
    pub diff_right: frust::ScrollController,
    pub next_doc_id: u64,
    /// App badge / about icon (0.47 assets/icon-ui.png).
    pub app_icon: Option<frust::ImageSource>,
    /// Floating formula editor (click a rendered formula to open it).
    pub formula_edit: Option<crate::model::FormulaDialog>,
    /// Shared focus handle for the formula editor popup's LaTeX field.
    pub formula_focus: frust::FocusHandle,
    /// Floating Mermaid editor (click a rendered diagram to open it).
    pub mermaid_edit: Option<crate::model::MermaidDialog>,
    /// Shared focus handle for the Mermaid editor popup's source field.
    pub mermaid_focus: frust::FocusHandle,
}

impl State {
    pub fn active_index(&self) -> usize {
        self.active.min(self.docs.len().saturating_sub(1))
    }

    pub fn doc(&self) -> &Doc {
        &self.docs[self.active_index()]
    }

    pub fn doc_mut(&mut self) -> &mut Doc {
        let i = self.active_index();
        &mut self.docs[i]
    }

    /// Word and character counts of the current text selection, if any.
    /// Checks the active compare pane first, then falls back to the primary
    /// editor and split secondary pane so a selection made in any visible
    /// pane is reflected in the status bar.
    pub fn selected_counts(&self) -> Option<(usize, usize)> {
        let doc = self.doc();
        let mut candidates: Vec<&frust_markdown_editor::EditorState> = Vec::new();
        if self.view_mode == DocMode::Compare && self.compare_side == CompareSide::Render {
            if let Some(m) = doc.mirror.as_ref() {
                candidates.push(m);
            }
            candidates.push(&doc.editor);
        } else {
            candidates.push(&doc.editor);
            if let Some(m) = doc.mirror.as_ref() {
                candidates.push(m);
            }
        }
        if let Some(s) = doc.split.as_ref() {
            candidates.push(s);
        }
        candidates.into_iter().find_map(|ed| {
            ed.selected_text().map(|text| {
                let words = text.split_whitespace().count();
                let chars = char_count_without_whitespace(&text);
                (words, chars)
            })
        })
    }

    pub fn tr(&self, zh: &'static str) -> String {
        t(self.lang, zh).to_string()
    }

    pub fn set_message(&mut self, msg: impl Into<String>) {
        self.message = msg.into();
        self.find.index = 0;
    }

    pub fn apply_look(&mut self) {
        for doc in &mut self.docs {
            doc.apply_look(self.appearance, &self.page, self.paginated);
        }
        if let Some(p) = self.print.as_mut() {
            p.set_style(crate::theme::editor_style(self.appearance));
            p.set_paper(self.page.paper(true));
        }
        if self.view_mode == DocMode::Compare {
            self.apply_compare_zoom();
        }
    }

    // -- split / compare / paste mode (0.47 details) --------------------------

    pub fn alloc_doc_id(&mut self) -> u64 {
        let id = self.next_doc_id;
        self.next_doc_id += 1;
        id
    }

    /// Applies the global view mode to document `i` (creating / dropping the
    /// compare mirror) and refreshes its look.
    fn adopt_view_mode(&mut self, i: usize) {
        if i >= self.docs.len() {
            return;
        }
        let (mode, appearance, page, paginated, paste, split_open) = (
            self.view_mode,
            self.appearance,
            self.page,
            self.paginated,
            self.paste_mode,
            self.split_open,
        );
        let doc = &mut self.docs[i];
        let needs = doc.mode != mode || (mode == DocMode::Compare && doc.mirror.is_none());
        if needs {
            doc.set_mode(mode, appearance, &page, paginated);
        }
        doc.apply_look(appearance, &page, paginated);
        if mode != DocMode::Compare && split_open {
            doc.ensure_split_pane();
            doc.apply_look(appearance, &page, paginated);
            let z = doc.zoom;
            if let Some(s) = doc.split.as_mut() {
                s.set_zoom(z);
            }
        }
        apply_paste_settings(doc, paste);
    }

    /// Brings mirror / split panes / diff read-only flags in line with the
    /// current mode after a mode, tab or split change.
    pub fn after_mode_change(&mut self) {
        match self.view_mode {
            DocMode::Compare => {
                self.refresh_compare_mirror();
                self.apply_compare_zoom();
                self.apply_diff_readonly();
            }
            _ => {
                if self.split_open {
                    let (appearance, page, paginated, paste) = (
                        self.appearance,
                        self.page,
                        self.paginated,
                        self.paste_mode,
                    );
                    let doc = self.doc_mut();
                    doc.ensure_split_pane();
                    doc.apply_look(appearance, &page, paginated);
                    let z = doc.zoom;
                    if let Some(s) = doc.split.as_mut() {
                        s.set_zoom(z);
                    }
                    apply_paste_settings(doc, paste);
                }
            }
        }
    }

    /// Switches the active tab (also keeps the global view mode).
    pub fn activate(&mut self, i: usize) {
        if i >= self.docs.len() {
            return;
        }
        self.tab_selection.clear();
        self.active = i;
        self.was_in_table = false;
        self.popup = Popup::None;
        self.tab_menu = None;
        self.adopt_view_mode(i);
        self.after_mode_change();
    }

    /// Right-click on a document tab: activate it and open its context menu.
    pub fn show_tab_menu(&mut self, i: usize) {
        if i >= self.docs.len() {
            return;
        }
        let id = self.docs[i].id;
        self.activate(i);
        self.ribbon_menu = None;
        self.hover = None;
        self.tab_menu = Some(id);
    }

    pub fn doc_index_by_id(&self, id: u64) -> Option<usize> {
        self.docs.iter().position(|d| d.id == id)
    }

    fn doc_index_by_path(&self, path: &Path) -> Option<usize> {
        // Exact matches also work when a file has been removed or is inaccessible.
        let exact = self
            .docs
            .iter()
            .position(|d| d.path.as_deref() == Some(path));
        if exact.is_some() || self.docs.iter().all(|d| d.path.is_none()) {
            return exact;
        }

        // Resolve aliases only for comparison. Keep the original path for display and saves.
        let target = std::fs::canonicalize(path).ok()?;
        self.docs.iter().enumerate().find_map(|(i, doc)| {
            let open = std::fs::canonicalize(doc.path.as_ref()?).ok()?;
            (open == target).then_some(i)
        })
    }

    pub fn save_doc_id(&mut self, id: u64) -> bool {
        if let Some(i) = self.doc_index_by_id(id) {
            self.save_index(i)
        } else {
            false
        }
    }

    pub fn save_as_doc_id(&mut self, id: u64) -> bool {
        if let Some(i) = self.doc_index_by_id(id) {
            self.save_as_index(i)
        } else {
            false
        }
    }

    pub fn toggle_doc_pin(&mut self, id: u64) {
        if let Some(i) = self.doc_index_by_id(id) {
            self.docs[i].pinned = !self.docs[i].pinned;
            let pinned = self.docs[i].pinned;
            self.message = if pinned {
                self.tr("已固定标签")
            } else {
                self.tr("已取消固定标签")
            };
        }
    }

    pub fn open_doc_location(&mut self, id: u64) {
        let Some(path) = self
            .doc_index_by_id(id)
            .and_then(|i| self.docs[i].path.clone())
        else {
            self.message = self.tr("请先保存文件");
            return;
        };
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            let _ = std::process::Command::new("explorer.exe")
                .raw_arg(format!("/select,\"{}\"", path.display()))
                .spawn();
        }
        #[cfg(not(windows))]
        {
            if let Some(dir) = path.parent() {
                let _ = std::process::Command::new("xdg-open").arg(dir).spawn();
            }
        }
    }

    pub fn open_doc_in_new_window(&mut self, id: u64) {
        let Some(path) = self
            .doc_index_by_id(id)
            .and_then(|i| self.docs[i].path.clone())
        else {
            self.message = self.tr("请先保存文件");
            return;
        };
        let exe = match std::env::current_exe() {
            Ok(v) => v,
            Err(err) => {
                self.message = format!("{}: {err}", self.tr("无法打开独立窗口"));
                return;
            }
        };
        match std::process::Command::new(exe).arg(&path).spawn() {
            Ok(_) => self.message = self.tr("已在新窗口打开"),
            Err(err) => self.message = format!("{}: {err}", self.tr("无法打开独立窗口")),
        }
    }

    pub fn request_close_id(&mut self, id: u64) {
        if let Some(i) = self.doc_index_by_id(id) {
            self.request_close(i);
        }
    }

    /// Requests closing the tabs with `ids`; keeps `keep` active if it
    /// survives. Dirty tabs share one confirmation dialog (save all / discard
    /// all / cancel).
    pub fn request_close_ids(&mut self, ids: Vec<u64>, keep: Option<u64>) {
        let ids: Vec<u64> = ids
            .into_iter()
            .filter(|id| self.docs.iter().any(|d| d.id == *id))
            .collect();
        if ids.is_empty() {
            return;
        }
        let dirty = self
            .docs
            .iter()
            .any(|d| ids.contains(&d.id) && d.is_dirty());
        if dirty {
            self.dialog = Some(Dialog::ConfirmCloseMany { ids, keep });
        } else {
            self.close_docs_by_id(&ids, keep);
        }
    }

    pub fn close_other_tabs(&mut self, id: u64) {
        let ids: Vec<u64> = self
            .docs
            .iter()
            .filter(|d| d.id != id)
            .map(|d| d.id)
            .collect();
        self.request_close_ids(ids, Some(id));
    }

    pub fn close_tabs_to_right(&mut self, id: u64) {
        let Some(i) = self.doc_index_by_id(id) else {
            return;
        };
        let ids: Vec<u64> = self.docs[i + 1..].iter().map(|d| d.id).collect();
        self.request_close_ids(ids, Some(id));
    }

    pub fn close_all_tabs(&mut self) {
        let ids: Vec<u64> = self.docs.iter().map(|d| d.id).collect();
        self.request_close_ids(ids, None);
    }

    pub fn close_docs_by_id(&mut self, ids: &[u64], keep: Option<u64>) {
        if ids.is_empty() {
            return;
        }
        let active_id = self.docs.get(self.active_index()).map(|d| d.id);
        let old_active = self.active;
        self.docs.retain(|d| !ids.contains(&d.id));
        self.tab_selection
            .retain(|id| self.docs.iter().any(|d| d.id == *id));
        if let Some(id) = self.compare_target
            && !self.docs.iter().any(|d| d.id == id)
        {
            self.compare_target = None;
        }
        if self.docs.is_empty() {
            self.untitled_seq += 1;
            let name = format!("{}{}.md", t(self.lang, "未命名"), self.untitled_seq);
            let id = self.alloc_doc_id();
            let mut doc = Doc::new(id, name, "");
            doc.apply_look(self.appearance, &self.page, self.paginated);
            self.docs.push(doc);
            self.active = 0;
        } else if let Some(k) = keep
            && let Some(pos) = self.doc_index_by_id(k)
        {
            self.active = pos;
        } else if let Some(aid) = active_id
            && let Some(pos) = self.doc_index_by_id(aid)
        {
            self.active = pos;
        } else {
            self.active = old_active.min(self.docs.len() - 1);
        }
        self.tab_menu = None;
        self.hover = None;
        self.adopt_view_mode(self.active);
        self.after_mode_change();
        self.message = self.tr("已关闭");
    }

    /// Plain or Ctrl-modified click on a document tab. A Ctrl+click records
    /// the tab in the multi-selection queue, keeping only the two most recent
    /// distinct clicks; once two are selected the ribbon switches to View so
    /// the Diff command can compare them.
    pub fn click_doc_tab(&mut self, i: usize, ctrl: bool) {
        if i >= self.docs.len() {
            return;
        }
        if !ctrl {
            self.activate(i);
            return;
        }
        let id = self.docs[i].id;
        self.tab_selection.retain(|&x| x != id);
        self.tab_selection.push(id);
        while self.tab_selection.len() > 2 {
            self.tab_selection.remove(0);
        }
        self.popup = Popup::None;
        if self.tab_selection.len() >= 2 {
            self.tab = Tab::View;
            self.message = self.tr("已选择两个文件");
        } else {
            self.message = self.tr("已选择一个文件");
        }
    }

    /// The two currently selected tabs as `(left_index, right_index)`, in the
    /// order they were Ctrl-clicked (oldest first).
    pub fn selected_tab_pair(&self) -> Option<(usize, usize)> {
        if self.docs.len() < 2 {
            return None;
        }
        let mut indices: Vec<usize> = Vec::with_capacity(2);
        for id in &self.tab_selection {
            if let Some(pos) = self.docs.iter().position(|d| d.id == *id)
                && !indices.contains(&pos)
            {
                indices.push(pos);
            }
        }
        if indices.len() == 2 {
            Some((indices[0], indices[1]))
        } else {
            None
        }
    }

    /// Moves tab `from` to position `to`, keeping the active document and
    /// id-based selection / compare target attached to the same documents.
    pub fn move_doc_tab(&mut self, from: usize, to: usize) {
        let len = self.docs.len();
        if from >= len || len < 2 {
            return;
        }
        let to = to.min(len - 1);
        if from == to {
            return;
        }
        let active_id = self.docs.get(self.active_index()).map(|d| d.id);
        let doc = self.docs.remove(from);
        self.docs.insert(to, doc);
        if let Some(id) = active_id
            && let Some(pos) = self.docs.iter().position(|d| d.id == id)
        {
            self.active = pos;
        }
    }

    /// View → Diff handler: with two Ctrl-selected tabs, starts a diff compare
    /// of those two documents (in click order); otherwise toggles the current
    /// compare view's diff highlighting.
    pub fn diff_button(&mut self) {
        if let Some((a, b)) = self.selected_tab_pair() {
            let already = self.view_mode == DocMode::Compare
                && self.diff_mode
                && self.active_index() == a
                && self.compare_target == Some(self.docs[b].id);
            if already {
                self.toggle_diff_mode();
            } else {
                self.compare_selected_pair(a, b);
            }
            return;
        }
        self.toggle_diff_mode();
    }

    pub fn compare_selected_pair(&mut self, a: usize, b: usize) {
        if a >= self.docs.len() || b >= self.docs.len() || a == b {
            return;
        }
        let right_id = self.docs[b].id;
        self.active = a;
        self.compare_target = Some(right_id);
        self.diff_mode = true;
        self.was_in_table = false;
        self.popup = Popup::None;
        self.tab = Tab::View;
        self.set_doc_mode(DocMode::Compare);
        self.message = self.tr("差异对比");
    }

    /// Index of the document shown in the compare view's right pane.
    pub fn compare_target_index(&self) -> usize {
        match self.compare_target {
            Some(id) => self
                .docs
                .iter()
                .position(|d| d.id == id)
                .unwrap_or_else(|| self.active_index()),
            None => self.active_index(),
        }
    }

    /// Refreshes the compare mirror text from the selected right-hand
    /// document (or the active document when "follow" is selected).
    pub fn refresh_compare_mirror(&mut self) {
        let ai = self.active_index();
        if self.docs.get(ai).map(|d| d.mode != DocMode::Compare).unwrap_or(true) {
            return;
        }
        let ti = self.compare_target_index();
        let text = if ti == ai {
            self.docs[ai].editor.markdown()
        } else {
            self.docs[ti].markdown()
        };
        self.docs[ai].set_mirror_text(&text);
    }

    pub fn apply_compare_zoom(&mut self) {
        let ai = self.active_index();
        let Some(doc) = self.docs.get_mut(ai) else {
            return;
        };
        if doc.mode != DocMode::Compare {
            return;
        }
        doc.editor.set_zoom(self.compare_source_zoom);
        if let Some(m) = doc.mirror.as_mut() {
            m.set_zoom(self.compare_render_zoom);
        }
    }

    /// Diff mode makes both compare panes read-only (0.47).
    pub fn apply_diff_readonly(&mut self) {
        let ai = self.active_index();
        let diff = self.view_mode == DocMode::Compare && self.diff_mode;
        if let Some(doc) = self.docs.get_mut(ai) {
            if doc.mode == DocMode::Compare {
                doc.editor.set_read_only(diff);
            }
        }
    }

    /// Compare view scroll sync (0.47 `syncPanes`): copies the origin pane's
    /// scroll fraction onto the other pane (editors only; the diff lists use
    /// their own scroll controllers).
    pub fn sync_compare_scroll(&mut self, from: CompareSide) {
        if self.view_mode != DocMode::Compare || !self.sync_scroll || self.diff_mode {
            return;
        }
        let ai = self.active_index();
        let Some(doc) = self.docs.get_mut(ai) else {
            return;
        };
        match from {
            CompareSide::Source => {
                let (_, max_s) = doc.editor.max_scroll();
                if max_s <= 1.0 {
                    return;
                }
                let frac = (doc.editor.scroll_y / max_s).clamp(0.0, 1.0);
                if let Some(m) = doc.mirror.as_mut() {
                    let (_, max_r) = m.max_scroll();
                    if max_r > 1.0 {
                        let x = m.scroll_x;
                        let _ = m.set_scroll(x, frac * max_r);
                    }
                }
            }
            CompareSide::Render => {
                let Some(m) = doc.mirror.as_ref() else {
                    return;
                };
                let (_, max_r) = m.max_scroll();
                if max_r <= 1.0 {
                    return;
                }
                let frac = (m.scroll_y / max_r).clamp(0.0, 1.0);
                let (_, max_s) = doc.editor.max_scroll();
                if max_s > 1.0 {
                    let x = doc.editor.scroll_x;
                    let _ = doc.editor.set_scroll(x, frac * max_s);
                }
            }
        }
    }

    pub fn set_compare_target(&mut self, target: Option<u64>) {
        self.compare_target = target;
        self.refresh_compare_mirror();
    }

    pub fn set_compare_side(&mut self, side: CompareSide) {
        if self.compare_side != side {
            self.compare_side = side;
        }
    }

    /// Non-compare split toggle (disabled in compare mode).
    pub fn toggle_split(&mut self) {
        if self.view_mode == DocMode::Compare {
            self.message = self.tr("对照模式始终分屏");
            return;
        }
        self.split_open = !self.split_open;
        self.after_mode_change();
        self.message = self.tr(if self.split_open { "分屏" } else { "关闭分屏" });
    }

    /// Picks the shared split axis; in non-compare modes this also opens the
    /// split (0.47 `chooseSplitAxis`).
    pub fn choose_split_axis(&mut self, axis: SplitAxis) {
        self.split_axis = axis;
        if self.view_mode != DocMode::Compare {
            if !self.split_open {
                self.split_open = true;
            }
            self.after_mode_change();
        }
    }

    pub fn toggle_sync_scroll(&mut self) {
        if self.view_mode != DocMode::Compare {
            self.message = self.tr("仅对照模式支持同步滚动");
            return;
        }
        self.sync_scroll = !self.sync_scroll;
        self.message = self.tr(if self.sync_scroll {
            "已开启同步滚动"
        } else {
            "已关闭同步滚动"
        });
    }

    pub fn toggle_diff_mode(&mut self) {
        if self.view_mode != DocMode::Compare {
            self.message = self.tr("仅对照模式支持差异高亮");
            return;
        }
        self.diff_mode = !self.diff_mode;
        self.apply_diff_readonly();
        self.message = self.tr(if self.diff_mode {
            "差异对比"
        } else {
            "源码对照"
        });
    }

    /// True when the workspace shows two panes.
    pub fn split_visible(&self) -> bool {
        self.view_mode == DocMode::Compare || self.split_open
    }

    pub fn split_ratio(&self) -> f32 {
        if self.view_mode == DocMode::Compare {
            self.compare_split
        } else {
            self.split_ratio
        }
    }

    /// Sets the divider ratio (clamped to 28–72) for the current layout.
    pub fn set_split_ratio(&mut self, ratio: f32) {
        let r = ratio.clamp(MIN_SPLIT, MAX_SPLIT);
        if self.view_mode == DocMode::Compare {
            self.compare_split = r;
        } else {
            self.split_ratio = r;
        }
    }

    /// Double-clicking the divider resets it (46% compare, 50% split).
    pub fn reset_split_ratio(&mut self) {
        if self.view_mode == DocMode::Compare {
            self.compare_split = DEFAULT_COMPARE_SPLIT;
        } else {
            self.split_ratio = DEFAULT_SPLIT;
        }
    }

    pub fn set_paste_mode(&mut self, mode: PasteMode) {
        self.paste_mode = mode;
        self.popup = Popup::None;
        for doc in &mut self.docs {
            apply_paste_settings(doc, mode);
        }
        let label = match mode {
            PasteMode::Rich => "保留格式",
            PasteMode::Plain => "纯文本",
            PasteMode::Markdown => "Markdown",
            PasteMode::Image => "图片",
        };
        self.message = format!("{}: {}", t(self.lang, "粘贴模式"), t(self.lang, label));
    }

    /// Applies the image/paste settings (embedded images are only allowed in
    /// the 图片 paste mode) to every document pane.
    pub fn apply_paste_mode(&mut self) {
        let mode = self.paste_mode;
        for doc in &mut self.docs {
            apply_paste_settings(doc, mode);
        }
    }

    pub fn new_blank(&mut self) {
        self.untitled_seq += 1;
        let name = format!("{}{}.md", t(self.lang, "未命名"), self.untitled_seq);
        let id = self.alloc_doc_id();
        let mut doc = Doc::new(id, name, "");
        doc.apply_look(self.appearance, &self.page, self.paginated);
        self.tab_selection.clear();
        self.tab_menu = None;
        self.docs.push(doc);
        self.active = self.docs.len() - 1;
        self.adopt_view_mode(self.active);
        self.after_mode_change();
        self.message = t(self.lang, "新建文档").to_string();
    }

    pub fn open_files(&mut self) {
        let Some(paths) = rfd::FileDialog::new()
            .add_filter("Markdown", &["md", "markdown", "txt"])
            .pick_files()
        else {
            return;
        };
        self.open_paths(paths);
    }

    fn open_paths(&mut self, paths: Vec<PathBuf>) {
        for path in paths {
            self.open_path(path);
        }
    }

    pub fn open_path(&mut self, path: PathBuf) {
        // Reuse the editor before reading from disk so a stale second tab
        // cannot overwrite edits made in the first.
        if let Some(i) = self.doc_index_by_path(&path) {
            self.activate(i);
            self.message = t(self.lang, "已打开").to_string();
            return;
        }
        let (info, text) = match crate::export::read_document(&path) {
            Ok(pair) => pair,
            Err(err) => {
                self.message = format!("{}: {err}", t(self.lang, "打开失败"));
                return;
            }
        };
        // Replace a pristine sample/blank tab, otherwise append (0.47 rule).
        let single_pristine = self.docs.len() == 1
            && !self.docs[0].is_dirty()
            && self.docs[0].path.is_none();
        let id = self.alloc_doc_id();
        let mut doc = Doc::new(id, String::new(), &text);
        doc.path = Some(path);
        doc.meta = crate::model::FileMeta {
            encoding: info.encoding,
            bom: info.bom,
            eol: info.eol,
        };
        doc.apply_look(self.appearance, &self.page, self.paginated);
        doc.editor.mark_saved();
        self.tab_selection.clear();
        self.tab_menu = None;
        if single_pristine {
            self.docs[0] = doc;
            self.active = 0;
        } else {
            self.docs.push(doc);
            self.active = self.docs.len() - 1;
        }
        self.adopt_view_mode(self.active);
        self.after_mode_change();
        self.message = t(self.lang, "已打开").to_string();
    }

    pub fn save(&mut self) -> bool {
        let i = self.active;
        if self.docs[i].path.is_none() {
            return self.save_as();
        }
        self.save_index(i)
    }

    pub fn save_index(&mut self, i: usize) -> bool {
        let Some(path) = self.docs[i].path.clone() else {
            return self.save_as_index(i);
        };
        self.save_to_path(i, path)
    }

    pub fn save_as(&mut self) -> bool {
        let i = self.active;
        self.save_as_index(i)
    }

    pub fn save_as_index(&mut self, i: usize) -> bool {
        let name = self.docs[i].title(self.lang);
        let Some(path) = rfd::FileDialog::new()
            .add_filter("Markdown", &["md", "markdown"])
            .set_file_name(&name)
            .save_file()
        else {
            return false;
        };
        self.save_to_path(i, path)
    }

    fn save_to_path(&mut self, i: usize, path: PathBuf) -> bool {
        let doc = &mut self.docs[i];
        let text = doc.markdown();
        let meta = &doc.meta;
        match crate::export::write_document(&path, &text, &meta.encoding, meta.bom, &meta.eol) {
            Ok(()) => {
                doc.path = Some(path);
                doc.editor.mark_saved();
                doc.dirty_override = false;
                self.message = t(self.lang, "已保存").to_string();
                true
            }
            Err(err) => {
                self.message = format!("{}: {err}", t(self.lang, "保存失败"));
                false
            }
        }
    }

    /// Closes tab `i` (after any save prompt was answered).
    pub fn close_now(&mut self, i: usize) {
        if i >= self.docs.len() {
            return;
        }
        let closed_id = self.docs[i].id;
        self.tab_menu = None;
        self.docs.remove(i);
        self.tab_selection.retain(|&id| id != closed_id);
        // A compare target that was just closed falls back to "follow".
        if let Some(id) = self.compare_target {
            if !self.docs.iter().any(|d| d.id == id) {
                self.compare_target = None;
            }
        }
        if self.docs.is_empty() {
            self.untitled_seq += 1;
            let name = format!("{}{}.md", t(self.lang, "未命名"), self.untitled_seq);
            let id = self.alloc_doc_id();
            let mut doc = Doc::new(id, name, "");
            doc.apply_look(self.appearance, &self.page, self.paginated);
            self.docs.push(doc);
            self.active = 0;
        } else if self.active >= self.docs.len() {
            self.active = self.docs.len() - 1;
        } else if i < self.active {
            self.active -= 1;
        }
        self.adopt_view_mode(self.active);
        self.after_mode_change();
        self.message = t(self.lang, "已关闭").to_string();
    }

    pub fn request_close(&mut self, i: usize) {
        if i >= self.docs.len() {
            return;
        }
        if self.docs[i].is_dirty() {
            self.dialog = Some(Dialog::ConfirmClose(i));
        } else {
            self.close_now(i);
        }
    }

    pub fn request_exit(&mut self) {
        if self.docs.iter().any(|d| d.is_dirty()) {
            self.dialog = Some(Dialog::ConfirmExit);
        } else {
            frust::push_window_command(frust::WindowCommand::RequestClose);
        }
    }

    pub fn save_prefs(&self) {
        let mut out = String::from("version=2\n");
        out.push_str(&format!(
            "ribbon_collapsed={}\n",
            if self.ribbon_collapsed { 1 } else { 0 }
        ));
        let o = self.ribbon_options;
        out.push_str(&format!("ribbon_show_labels={}\n", if o.show_labels { 1 } else { 0 }));
        out.push_str(&format!(
            "ribbon_show_group_labels={}\n",
            if o.show_group_labels { 1 } else { 0 }
        ));
        out.push_str(&format!("ribbon_center={}\n", if o.center { 1 } else { 0 }));
        out.push_str(&format!("ribbon_auto_hide={}\n", if o.auto_hide { 1 } else { 0 }));
        out.push_str(&format!("ribbon_pinned={}\n", if o.pinned { 1 } else { 0 }));
        out.push_str(&format!("ribbon_compact={}\n", if o.compact { 1 } else { 0 }));
        out.push_str(&format!("ribbon_two_row={}\n", if o.two_row { 1 } else { 0 }));
        out.push_str(&format!("ribbon_order={}\n", o.order));
        let mut keys: Vec<&String> = self.ribbon_group_widths.keys().collect();
        keys.sort();
        for name in keys {
            if let Some(w) = self.ribbon_group_widths.get(name) {
                out.push_str(&format!("group_width={name}\t{w:.2}\n"));
            }
        }
        let path = prefs_path();
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let _ = std::fs::write(path, out);
    }

    pub fn toggle_ribbon_collapsed(&mut self) {
        self.ribbon_collapsed = !self.ribbon_collapsed;
        self.ribbon_last_tab_click = None;
        self.save_prefs();
    }

    pub fn set_ribbon_collapsed(&mut self, collapsed: bool) {
        if self.ribbon_collapsed != collapsed {
            self.ribbon_collapsed = collapsed;
            self.save_prefs();
        }
    }

    /// Clicking a ribbon tab: expands a hidden ribbon first; a second click
    /// on the same tab within the double-click window hides the ribbon.
    pub fn activate_ribbon_tab(&mut self, tab: Tab) {
        if self.ribbon_collapsed {
            self.ribbon_collapsed = false;
            self.ribbon_last_tab_click = None;
            self.save_prefs();
        } else {
            let now = Instant::now();
            let double = self.ribbon_last_tab_click.as_ref().is_some_and(|(t, at)| {
                *t == tab && now.duration_since(*at) <= Duration::from_millis(350)
            });
            if double {
                self.ribbon_collapsed = true;
                self.ribbon_last_tab_click = None;
                self.save_prefs();
            } else {
                self.ribbon_last_tab_click = Some((tab, now));
            }
        }
        self.tab = tab;
        self.popup = Popup::None;
    }

    pub fn finish_ribbon_resize(&mut self) {
        if self.ribbon_resize.take().is_some() {
            self.save_prefs();
        }
    }

    pub fn cycle_appearance(&mut self) {
        let order = Appearance::ORDER;
        let pos = order
            .iter()
            .position(|a| *a == self.appearance)
            .unwrap_or(0);
        self.appearance = order[(pos + 1) % order.len()];
        self.apply_theme();
    }

    pub fn set_appearance(&mut self, appearance: Appearance) {
        self.appearance = appearance;
        self.apply_theme();
    }

    pub fn apply_theme(&mut self) {
        let dark = self.appearance.is_dark();
        let mut theme = frust::Theme::neutral().with_brightness(if dark {
            frust::Brightness::Dark
        } else {
            frust::Brightness::Light
        });
        // Menus, ribbon, tabs and dialogs use Microsoft YaHei Light, with
        // Microsoft YaHei / Segoe UI as fallbacks, independent of theme
        // brightness.
        let family = frust::authoring::text::FontFamily::stack([
            "Microsoft YaHei",
            "Segoe UI",
        ]);
        {
            let ts = &mut theme.type_scale;
            macro_rules! set_ui_family {
                ($($field:ident),* $(,)?) => {
                    $(ts.$field.family = family.clone();)*
                };
            }
            macro_rules! set_ui_light {
                ($($field:ident),* $(,)?) => {
                    $(ts.$field.weight = frust::authoring::text::FontWeight::LIGHT;)*
                };
            }
            set_ui_family!(
                display_large,
                display_medium,
                display_small,
                headline_large,
                headline_medium,
                headline_small,
                title_large,
                title_medium,
                title_small,
                body_large,
                body_medium,
                body_small,
                label_large,
                label_medium,
                label_small,
                display_large_emphasized,
                display_medium_emphasized,
                display_small_emphasized,
                headline_large_emphasized,
                headline_medium_emphasized,
                headline_small_emphasized,
                title_large_emphasized,
                title_medium_emphasized,
                title_small_emphasized,
                body_large_emphasized,
                body_medium_emphasized,
                body_small_emphasized,
                label_large_emphasized,
                label_medium_emphasized,
                label_small_emphasized,
            );
            // Non-emphasized shell text uses the Light face (300), so every
            // un-bolded label/input renders with Microsoft YaHei Light.
            set_ui_light!(
                display_large,
                display_medium,
                display_small,
                headline_large,
                headline_medium,
                headline_small,
                title_large,
                title_medium,
                title_small,
                body_large,
                body_medium,
                body_small,
                label_large,
                label_medium,
                label_small,
            );
        }
        frust::set_app_theme(theme);
        self.apply_look();
    }

    pub fn set_lang(&mut self, lang: Lang) {
        self.lang = lang;
    }

    pub fn set_doc_mode(&mut self, mode: DocMode) {
        self.view_mode = mode;
        let (appearance, page, paginated) = (self.appearance, self.page, self.paginated);
        let ai = self.active_index();
        if let Some(doc) = self.docs.get_mut(ai) {
            doc.set_mode(mode, appearance, &page, paginated);
            doc.apply_look(appearance, &page, paginated);
        }
        if self.tab == Tab::Table && mode != DocMode::Render {
            self.tab = Tab::View;
        }
        self.after_mode_change();
    }

    /// Zoom shown in the ribbon for the active pane/document.
    pub fn active_zoom(&self) -> f32 {
        if self.view_mode == DocMode::Compare {
            match self.compare_side {
                CompareSide::Source => self.compare_source_zoom,
                CompareSide::Render => self.compare_render_zoom,
            }
        } else {
            self.doc().zoom
        }
    }

    pub fn zoom_by(&mut self, delta: f32) {
        let side = self.compare_side;
        self.zoom_by_side(delta, side);
    }

    /// Zooms one compare pane (`side`) or the whole document in other modes.
    pub fn zoom_by_side(&mut self, delta: f32, side: CompareSide) {
        if self.view_mode == DocMode::Compare {
            let cur = match side {
                CompareSide::Source => self.compare_source_zoom,
                CompareSide::Render => self.compare_render_zoom,
            };
            let z = (((cur * 100.0).round() + delta)
                .clamp(ZOOM_MIN * 100.0, ZOOM_MAX * 100.0))
                / 100.0;
            match side {
                CompareSide::Source => self.compare_source_zoom = z,
                CompareSide::Render => self.compare_render_zoom = z,
            }
            self.compare_side = side;
            self.apply_compare_zoom();
            return;
        }
        let doc = self.doc_mut();
        let z = (((doc.zoom * 100.0).round() + delta)
            .clamp(ZOOM_MIN * 100.0, ZOOM_MAX * 100.0))
            / 100.0;
        doc.zoom = z;
        doc.editor.set_zoom(z);
        if let Some(m) = doc.mirror.as_mut() {
            m.set_zoom(z);
        }
        if let Some(s) = doc.split.as_mut() {
            s.set_zoom(z);
        }
    }

    pub fn set_zoom(&mut self, zoom: f32) {
        let z = zoom.clamp(ZOOM_MIN, ZOOM_MAX);
        if self.view_mode == DocMode::Compare {
            match self.compare_side {
                CompareSide::Source => self.compare_source_zoom = z,
                CompareSide::Render => self.compare_render_zoom = z,
            }
            self.apply_compare_zoom();
            return;
        }
        let doc = self.doc_mut();
        doc.zoom = z;
        doc.editor.set_zoom(z);
        if let Some(m) = doc.mirror.as_mut() {
            m.set_zoom(z);
        }
        if let Some(s) = doc.split.as_mut() {
            s.set_zoom(z);
        }
    }

    pub fn toggle_paginated(&mut self) {
        self.paginated = !self.paginated;
        self.apply_look();
    }

    /// Opens the insert dialogs with their default text.
    pub fn open_insert(&mut self, dialog: Dialog) {
        match &dialog {
            Dialog::InsertLink => {
                self.input1.clear();
            }
            Dialog::InsertImage => {
                self.input1.clear();
                self.input2.clear();
            }
            Dialog::InsertMermaid => {
                self.input1 = "graph TD\n    A[开始] --> B[结束]".to_string();
            }
            Dialog::InsertFormula => {
                self.input1 = "E = mc^2".to_string();
            }
            Dialog::PageSetup => {
                self.margin_fields = [
                    fmt_mm(self.page.margin_top),
                    fmt_mm(self.page.margin_right),
                    fmt_mm(self.page.margin_bottom),
                    fmt_mm(self.page.margin_left),
                ];
            }
            _ => {}
        }
        self.dialog = Some(dialog);
        self.popup = Popup::None;
    }

    pub fn open_print_preview(&mut self) {
        let mut p = frust_markdown_editor::EditorState::with_markdown(&self.doc().markdown());
        crate::renderers::install(&mut p);
        p.set_style(crate::theme::editor_style(Appearance::Light));
        p.set_paper(self.page.paper(true));
        p.set_zoom(0.72);
        p.set_read_only(true);
        p.mark_saved();
        self.print = Some(p);
        self.dialog = Some(Dialog::PrintPreview);
    }

    /// Exports the active document.
    pub fn export_doc(&mut self, kind: ExportKind) {
        let parsed = crate::markdown::parse(&self.doc().markdown());
        let title = self.doc().title(self.lang);
        let stem = self
            .doc()
            .path
            .as_ref()
            .and_then(|p| p.file_stem())
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| "document".to_string());
        let page = self.page;
        let base_dir: Option<PathBuf> = self
            .doc()
            .path
            .as_ref()
            .and_then(|p| p.parent().map(|d| d.to_path_buf()));
        let base_ref = base_dir.as_deref();
        let result: Result<PathBuf, String> = match kind {
            ExportKind::Html => rfd::FileDialog::new()
                .add_filter("HTML", &["html", "htm"])
                .set_file_name(format!("{stem}.html"))
                .save_file()
                .ok_or_else(|| "cancelled".to_string())
                .and_then(|path| {
                    let html = crate::export::standalone_html_for(&parsed, &title, &page, base_ref);
                    std::fs::write(&path, html).map_err(|e| e.to_string())?;
                    Ok(path)
                }),
            ExportKind::Docx => rfd::FileDialog::new()
                .add_filter("Word document", &["docx"])
                .set_file_name(format!("{stem}.docx"))
                .save_file()
                .ok_or_else(|| "cancelled".to_string())
                .and_then(|path| {
                    let bytes = crate::export::docx_for(&parsed, &page, base_ref);
                    std::fs::write(&path, bytes).map_err(|e| e.to_string())?;
                    Ok(path)
                }),
            ExportKind::Doc => rfd::FileDialog::new()
                .add_filter("Word 97-2003", &["doc"])
                .set_file_name(format!("{stem}.doc"))
                .save_file()
                .ok_or_else(|| "cancelled".to_string())
                .and_then(|path| {
                    let text = crate::export::rtf_for(&parsed, &page, base_ref);
                    std::fs::write(&path, text.as_bytes()).map_err(|e| e.to_string())?;
                    Ok(path)
                }),
            ExportKind::Wps => rfd::FileDialog::new()
                .add_filter("WPS Writer", &["wps"])
                .set_file_name(format!("{stem}.wps"))
                .save_file()
                .ok_or_else(|| "cancelled".to_string())
                .and_then(|path| {
                    let text = crate::export::rtf_for(&parsed, &page, base_ref);
                    std::fs::write(&path, text.as_bytes()).map_err(|e| e.to_string())?;
                    Ok(path)
                }),
            ExportKind::Txt => rfd::FileDialog::new()
                .add_filter("Plain text", &["txt"])
                .set_file_name(format!("{stem}.txt"))
                .save_file()
                .ok_or_else(|| "cancelled".to_string())
                .and_then(|path| {
                    let text = crate::export::plain_text(&parsed);
                    std::fs::write(&path, text.as_bytes()).map_err(|e| e.to_string())?;
                    Ok(path)
                }),
            ExportKind::Pdf => rfd::FileDialog::new()
                .add_filter("PDF", &["pdf"])
                .set_file_name(format!("{stem}.pdf"))
                .save_file()
                .ok_or_else(|| "cancelled".to_string())
                .and_then(|path| {
                    let html = crate::export::standalone_print_html_for(&parsed, &title, &page, base_ref);
                    crate::export::export_pdf(&html, &path)?;
                    Ok(path)
                }),
        };
        match result {
            Ok(path) => {
                self.message = format!(
                    "{}: {}",
                    t(self.lang, "已导出"),
                    path.file_name()
                        .map(|n| n.to_string_lossy().to_string())
                        .unwrap_or_default()
                );
            }
            Err(err) if err == "cancelled" => {}
            Err(err) => self.message = err,
        }
        self.dialog = None;
    }

    /// Opens DocLite's own print settings dialog (printer, copies, page
    /// range). Printing itself goes straight to the spooler via GDI once the
    /// user confirms; no external editor is ever launched.
    pub fn print_doc(&mut self) {
        self.open_print_settings();
    }

    pub fn open_print_settings(&mut self) {
        self.print_from_preview = matches!(self.dialog, Some(Dialog::PrintPreview));
        self.print_range_mode = PrintRangeMode::All;
        self.refresh_printers();
        self.load_printer_details();
        self.recalc_print_pages();
        self.print_current_page = self.estimate_current_page();
        self.print_error.clear();
        self.dialog = Some(Dialog::PrintSettings);
        self.popup = Popup::None;
    }

    pub fn estimate_current_page(&self) -> usize {
        let count = self.print_page_count.max(1);
        let doc = self.doc();
        let zoom = doc.editor.zoom.max(0.1) as f32;
        let page_h = self.page.metrics().height_px * zoom;
        if page_h <= 1.0 {
            return 1;
        }
        let gap = 18.0 * zoom;
        let stride = (page_h + gap).max(1.0);
        let page = ((doc.editor.scroll_y / stride).floor() as isize + 1)
            .clamp(1, count as isize);
        page as usize
    }

    pub fn load_printer_details(&mut self) {
        let details = crate::print::printer_details(self.print_printer.trim());
        self.print_status = if self.print_printer.trim().is_empty() {
            "—".to_string()
        } else {
            details.status
        };
        self.print_driver = details.driver;
        self.print_port = details.port;
        self.print_location = if details.location.trim().is_empty() {
            self.print_port.clone()
        } else {
            details.location
        };
        self.print_comment = details.comment;
        self.print_paper_sources = details.paper_sources;
        self.print_duplex_capable = details.duplex_capable;
        if self.print_paper_source > self.print_paper_sources.len() {
            self.print_paper_source = 0;
        }
        if !self.print_duplex_capable {
            self.print_duplex = false;
        }
    }

    pub fn select_print_printer(&mut self, name: String) {
        self.print_printer = name;
        self.print_error.clear();
        self.popup = Popup::None;
        self.load_printer_details();
    }

    pub fn open_printer_properties(&mut self) {
        let printer = self.print_printer.trim().to_string();
        if printer.is_empty() {
            return;
        }
        crate::print::show_printer_properties(&printer);
        self.load_printer_details();
        self.print_error.clear();
    }

    pub fn refresh_printers(&mut self) {
        let (mut list, default) = crate::print::list_printers();
        if let Ok(pref) = std::env::var("DOCLITE_PRINTER") {
            let pref = pref.trim().to_string();
            if !pref.is_empty() {
                if !list.contains(&pref) {
                    list.insert(0, pref.clone());
                }
                self.printers = list;
                self.print_default = default;
                self.print_printer = pref;
                return;
            }
        }
        self.printers = list;
        self.print_default = default.clone();
        if self.print_printer.is_empty() || !self.printers.contains(&self.print_printer) {
            self.print_printer = if !default.is_empty() && self.printers.contains(&default) {
                default
            } else {
                self.printers.first().cloned().unwrap_or_default()
            };
        }
    }

    pub fn recalc_print_pages(&mut self) {
        let parsed = crate::markdown::parse(&self.doc().markdown());
        self.print_page_count = crate::print::page_count(&parsed, &self.page);
    }

    pub fn refresh_print_dialog(&mut self) {
        self.refresh_printers();
        self.load_printer_details();
        self.recalc_print_pages();
        self.print_current_page = self.estimate_current_page();
        self.print_error.clear();
    }

    pub fn cancel_print_settings(&mut self) {
        self.print_error.clear();
        if self.print_from_preview && self.print.is_some() {
            self.dialog = Some(Dialog::PrintPreview);
        } else {
            self.dialog = None;
        }
        self.print_from_preview = false;
    }

    pub fn confirm_print(&mut self) {
        let printer = self.print_printer.trim().to_string();
        if printer.is_empty() {
            self.print_error = self.tr("未找到打印机，请先在系统中安装打印机");
            return;
        }
        let copies: u32 = match self.print_copies.trim().parse::<u32>() {
            Ok(n) if (1..=99).contains(&n) => n,
            _ => {
                self.print_error = self.tr("份数应为 1–99");
                return;
            }
        };
        let mut range = match self.print_range_mode {
            PrintRangeMode::All | PrintRangeMode::Selection => String::new(),
            PrintRangeMode::Current => self.estimate_current_page().to_string(),
            PrintRangeMode::Pages => self.print_range.trim().to_string(),
            PrintRangeMode::Custom => self.print_custom_range.trim().to_string(),
        };
        if matches!(self.print_range_mode, PrintRangeMode::Pages | PrintRangeMode::Custom)
            && range.is_empty()
        {
            self.print_error = self.tr("请输入页码范围，例如 1,3,5-12");
            return;
        }
        let parsed_pages = crate::markdown::parse(&self.doc().markdown());
        let total_pages = self.print_page_count.max(1);
        if let Err(err) = crate::print::parse_page_range(&range, total_pages) {
            self.print_error = err;
            return;
        }
        let _ = &mut range;
        let title = self.doc().title(self.lang);
        let env_out = std::env::var("DOCLITE_PRINT_OUT")
            .ok()
            .filter(|s| !s.trim().is_empty())
            .map(PathBuf::from);
        let output_path = if let Some(p) = env_out {
            Some(p)
        } else if self.print_to_file {
            let stem = self
                .doc()
                .path
                .as_deref()
                .and_then(|p| p.file_stem())
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_else(|| "doclite".to_string());
            let picked = rfd::FileDialog::new()
                .set_title(self.tr("打印到文件"))
                .add_filter("打印文件", &["prn", "pdf"])
                .set_file_name(format!("{stem}.prn"))
                .save_file();
            match picked {
                Some(p) => Some(p),
                None => return,
            }
        } else {
            None
        };
        let paper_source = if self.print_paper_source == 0 {
            0
        } else {
            self.print_paper_sources
                .get(self.print_paper_source - 1)
                .map(|(_, id)| *id)
                .unwrap_or(0)
        };
        let mut opts = crate::print::PrintOptions::new(range.trim());
        opts.copies = copies;
        opts.collate = self.print_collate;
        opts.pages_per_sheet = self.print_per_sheet;
        opts.page_order = self.print_order;
        opts.separator = self.print_separator;
        opts.mirror = self.print_mirror;
        opts.duplex = self.print_duplex;
        opts.paper_source = paper_source;
        opts.odd_even = self.print_print_what;
        opts.fit_to_page = self.print_fit_to_page;
        opts.output_path = output_path.as_deref();
        match crate::print::print_document_with(&parsed_pages, &title, &self.page, &printer, &opts) {
            Ok(count) => {
                self.print_error.clear();
                self.dialog = None;
                self.print = None;
                self.print_from_preview = false;
                self.message = format!(
                    "{} · {} {}",
                    self.tr("打印任务已发送"),
                    count,
                    self.tr("页")
                );
            }
            Err(err) => {
                self.print_error = err;
            }
        }
    }

    // -- find & replace -----------------------------------------------------

    pub fn find_matches(&self) -> Vec<usize> {
        let text = self.doc().markdown();
        find_matches(
            &text,
            &self.find.query,
            self.find.case_sensitive,
            self.find.whole_word,
        )
    }

    pub fn replace_one(&mut self) {
        let text = self.doc().markdown();
        let matches = find_matches(
            &text,
            &self.find.query,
            self.find.case_sensitive,
            self.find.whole_word,
        );
        if matches.is_empty() {
            self.message = t(self.lang, "未找到").to_string();
            return;
        }
        let idx = self.find.index.min(matches.len() - 1);
        let start = matches[idx];
        let len = self.find.query.chars().count();
        let start_byte = char_to_byte(&text, start);
        let end_byte = char_to_byte(&text, start + len);
        let mut out = String::with_capacity(text.len() + self.find.replace.len());
        out.push_str(&text[..start_byte]);
        out.push_str(&self.find.replace);
        out.push_str(&text[end_byte..]);
        self.write_replaced(out);
        self.message = t(self.lang, "替换完成").to_string();
    }

    pub fn replace_all(&mut self) {
        let text = self.doc().markdown();
        let q = self.find.query.clone();
        if q.is_empty() {
            return;
        }
        let count = self
            .find_matches()
            .len();
        if count == 0 {
            self.message = t(self.lang, "未找到").to_string();
            return;
        }
        // Rebuild through repeated first-match replacement to respect
        // whole-word / case flags.
        let mut out = text.clone();
        let mut done = 0usize;
        loop {
            let m = find_matches(&out, &q, self.find.case_sensitive, self.find.whole_word);
            if m.is_empty() || done > 5000 {
                break;
            }
            let s = m[0];
            let sb = char_to_byte(&out, s);
            let eb = char_to_byte(&out, s + q.chars().count());
            let mut next = String::with_capacity(out.len());
            next.push_str(&out[..sb]);
            next.push_str(&self.find.replace);
            next.push_str(&out[eb..]);
            out = next;
            done += 1;
            // avoid infinite loop when replacement contains the query
            if self.find.replace.contains(&q) {
                break;
            }
        }
        self.write_replaced(out);
        self.message = format!("{} × {done}", t(self.lang, "替换完成"));
    }

    fn write_replaced(&mut self, new_text: String) {
        let doc = self.doc_mut();
        doc.editor.set_markdown(&new_text);
        doc.dirty_override = true;
        doc.sync_mirror();
        let reading = doc.mode == DocMode::Reading;
        if let Some(s) = doc.split.as_mut() {
            let (sx, sy) = (s.scroll_x, s.scroll_y);
            s.set_markdown(&new_text);
            s.set_read_only(reading);
            let _ = s.set_scroll(sx, sy);
        }
    }

    pub fn step_match(&mut self, forward: bool) {
        let n = self.find_matches().len();
        if n == 0 {
            self.find.index = 0;
            return;
        }
        let i = self.find.index.min(n - 1);
        self.find.index = if forward { (i + 1) % n } else { (i + n - 1) % n };
    }

    pub fn toggle_find(&mut self) {
        self.find.open = !self.find.open;
        self.popup = Popup::None;
    }

    /// Applies the page-setup dialog fields (mm strings → `PageSetup`).
    pub fn apply_page_setup(&mut self) {
        let old = self.page;
        let parse = |s: &str, fallback: f32| s.trim().parse::<f32>().ok().unwrap_or(fallback);
        self.page.margin_top = parse(&self.margin_fields[0], old.margin_top);
        self.page.margin_right = parse(&self.margin_fields[1], old.margin_right);
        self.page.margin_bottom = parse(&self.margin_fields[2], old.margin_bottom);
        self.page.margin_left = parse(&self.margin_fields[3], old.margin_left);
        self.page = self.page.normalized();
        self.margin_fields = [
            fmt_mm(self.page.margin_top),
            fmt_mm(self.page.margin_right),
            fmt_mm(self.page.margin_bottom),
            fmt_mm(self.page.margin_left),
        ];
        self.apply_look();
    }

    pub fn reset_page_setup(&mut self) {
        self.page = PageSetup::default();
        self.margin_fields = [
            fmt_mm(self.page.margin_top),
            fmt_mm(self.page.margin_right),
            fmt_mm(self.page.margin_bottom),
            fmt_mm(self.page.margin_left),
        ];
        self.apply_look();
    }

    /// Keeps the contextual 表格工具 tab in step with the caret.
    pub fn sync_table_tab(&mut self) {
        let doc = self.doc();
        let in_table = doc.editor.formatting().table && doc.mode == DocMode::Render;
        if in_table && !self.was_in_table && self.tab != Tab::Help {
            self.tab = Tab::Table;
        } else if !in_table && self.was_in_table && self.tab == Tab::Table {
            self.tab = Tab::Home;
        }
        self.was_in_table = in_table;
    }
}

pub fn fmt_mm(v: f32) -> String {
    if (v - v.round()).abs() < 0.05 {
        format!("{}", v.round() as i32)
    } else {
        format!("{v:.1}")
    }
}

fn char_to_byte(text: &str, char_idx: usize) -> usize {
    text.char_indices()
        .nth(char_idx)
        .map(|(i, _)| i)
        .unwrap_or(text.len())
}

/// Character-offset positions of `query` in `text`.
pub fn find_matches(text: &str, query: &str, case_sensitive: bool, whole_word: bool) -> Vec<usize> {
    if query.is_empty() {
        return Vec::new();
    }
    let hay: Vec<char> = if case_sensitive {
        text.chars().collect()
    } else {
        text.to_lowercase().chars().collect()
    };
    let needle: Vec<char> = if case_sensitive {
        query.chars().collect()
    } else {
        query.to_lowercase().chars().collect()
    };
    if needle.is_empty() || needle.len() > hay.len() {
        return Vec::new();
    }
    let is_word = |c: char| c.is_alphanumeric() || c == '_';
    let mut out = Vec::new();
    let mut i = 0;
    while i + needle.len() <= hay.len() {
        if hay[i..i + needle.len()] == needle[..] {
            let before_ok = !whole_word
                || i == 0
                || !is_word(hay[i - 1]);
            let after = i + needle.len();
            let after_ok = !whole_word
                || after >= hay.len()
                || !is_word(hay[after]);
            if before_ok && after_ok {
                out.push(i);
                i += needle.len();
                continue;
            }
        }
        i += 1;
    }
    out
}

pub fn char_count_without_whitespace(text: &str) -> usize {
    text.chars().filter(|c| !c.is_whitespace()).count()
}

/// Embedded clipboard images are only accepted in the 图片 paste mode; all
/// other modes keep the editor's image handling off so pasted text (HTML or
/// plain) is handled by [`crate::paste`] / the editor's plain insertion.
fn apply_paste_settings(doc: &mut Doc, mode: PasteMode) {
    let make = || {
        if mode == PasteMode::Image {
            frust_markdown_editor::ImageSettings::embed()
        } else {
            frust_markdown_editor::ImageSettings::disabled()
        }
    };
    doc.editor.set_image_settings(make());
    if let Some(s) = doc.split.as_mut() {
        s.set_image_settings(make());
    }
}

/// A second demo document used by `DOCLITE_EXTRA=1` to exercise the compare
/// view's target picker and diff highlighting (slightly different from
/// [`SAMPLE_DOC`]: one block changed, one block added).
pub const SAMPLE_DOC_B: &str = r#"
# 欢迎使用小文 Doc Lite
这是一款 **轻量、专注、Word 风格** 的 Markdown 编辑器。双击文字即可就地修改，选中文字后用功能区排版。
## 快速体验
- 标题：样式库切换 正文 / 标题 1–6
- 列表：项目符号、编号，Tab 多级缩进
- 对齐：左 / 居中 / 右 / 两端
- 表格：插入菜单中选择行列与样式，光标在表格内会出现“表格工具”
- 上下标：选中文字后点“上标 / 下标”，或直接输入 x^2^、H~2~O
- 公式：支持行内 $E = mc^2$，也支持独立成行的公式块
- 绘图：插入 Mermaid 代码块，渲染模式会直接显示图形
> 文字修改只改变内容；Markdown 语法字符会自动转义，未修改的块保持原文不变。
<!-- align:center -->
这一段演示段落居中。
| 功能 | 状态 | 说明 |
| --- | :---: | --- |
| 渲染与改字 | 已完成 | 双击块内编辑 |
| 标题 / 列表 | 已完成 | Word 式入口 |
| 表格 | 已完成 | GFM 表格 |
## 公式与上下标
质能方程：$E = mc^2$。水分子的化学式是 H~2~O，平方可以写成 x^2^。
$$
\int_{a}^{b} f(x)\,dx = F(b) - F(a)
$$
## Mermaid 绘图
~~~mermaid
graph TD
  A[打开文档] --> B{内容是否完成?}
  B -->|是| C[插入 Mermaid]
  B -->|否| D[继续编辑]
  C --> E[阅读 / 导出]
~~~
~~~ts
// 示例代码块
const editor = 'Doc Lite';
~~~

## 对照示例

这一段仅出现在对照文档中，用来演示差异高亮。
"#;

/// `DOCLITE_*` environment hooks (the 0.47 screenshot / demo hooks):
/// `DOCLITE_TAB`, `DOCLITE_MODE`, `DOCLITE_APPEARANCE`, `DOCLITE_PAGES`,
/// `DOCLITE_DIALOG`, `DOCLITE_ZOOM`.
fn apply_demo_hooks(state: &mut State) {
    if let Ok(tab) = std::env::var("DOCLITE_TAB") {
        state.tab = match tab.as_str() {
            "insert" => Tab::Insert,
            "view" => Tab::View,
            "table" => Tab::Table,
            "help" => Tab::Help,
            _ => Tab::Home,
        };
    }
    if let Ok(appearance) = std::env::var("DOCLITE_APPEARANCE") {
        state.set_appearance(match appearance.as_str() {
            "dark" => Appearance::Dark,
            "eye" => Appearance::Eye,
            "system" => Appearance::System,
            _ => Appearance::Light,
        });
    }
    if let Ok(v) = std::env::var("DOCLITE_PAGES") {
        match v.as_str() {
            "1" => state.paginated = true,
            "0" => state.paginated = false,
            _ => {}
        }
        state.apply_look();
    }
    if std::env::var("DOCLITE_EXTRA").map(|v| v == "1").unwrap_or(false) {
        let id = state.alloc_doc_id();
        let mut doc = Doc::new(id, "对照示例.md".to_string(), SAMPLE_DOC_B);
        doc.apply_look(state.appearance, &state.page, state.paginated);
        state.docs.push(doc);
        let idx = state.docs.len() - 1;
        state.adopt_view_mode(idx);
        state.after_mode_change();
    }
    if let Ok(sel) = std::env::var("DOCLITE_SELECT") {
        for part in sel.split(',') {
            if let Ok(idx) = part.trim().parse::<usize>() {
                state.click_doc_tab(idx, true);
            }
        }
        if std::env::var("DOCLITE_SELECT_DIFF").map(|v| v == "1").unwrap_or(false) {
            state.diff_button();
        }
    }
    if let Ok(axis) = std::env::var("DOCLITE_AXIS") {
        state.split_axis = if axis == "horizontal" {
            SplitAxis::Horizontal
        } else {
            SplitAxis::Vertical
        };
    }
    if let Ok(split) = std::env::var("DOCLITE_SPLIT") {
        match split.as_str() {
            "1" | "vertical" => state.split_open = true,
            "horizontal" => {
                state.split_open = true;
                state.split_axis = SplitAxis::Horizontal;
            }
            "0" => state.split_open = false,
            _ => {}
        }
        state.after_mode_change();
    }
    if std::env::var("DOCLITE_DIFF").map(|v| v == "1").unwrap_or(false) {
        state.diff_mode = true;
        state.apply_diff_readonly();
    }
    if let Ok(sync) = std::env::var("DOCLITE_SYNC") {
        state.sync_scroll = sync != "0";
    }
    if let Ok(z) = std::env::var("DOCLITE_ZOOM_SOURCE") {
        if let Ok(z) = z.parse::<f32>() {
            state.compare_source_zoom = z.clamp(ZOOM_MIN, ZOOM_MAX);
        }
    }
    if let Ok(z) = std::env::var("DOCLITE_ZOOM_RENDER") {
        if let Ok(z) = z.parse::<f32>() {
            state.compare_render_zoom = z.clamp(ZOOM_MIN, ZOOM_MAX);
        }
    }
    state.apply_compare_zoom();
    if let Ok(target) = std::env::var("DOCLITE_TARGET") {
        if let Ok(idx) = target.parse::<usize>() {
            if let Some(doc) = state.docs.get(idx) {
                state.compare_target = Some(doc.id);
            }
            state.refresh_compare_mirror();
        }
    }
    if let Ok(paste) = std::env::var("DOCLITE_PASTE") {
        state.set_paste_mode(match paste.as_str() {
            "plain" => PasteMode::Plain,
            "markdown" | "md" => PasteMode::Markdown,
            "image" | "img" => PasteMode::Image,
            _ => PasteMode::Rich,
        });
    }
    if let Ok(popup) = std::env::var("DOCLITE_POPUP") {
        if popup == "paste" {
            state.popup = Popup::PasteMode;
        }
    }
    if let Ok(idx) = std::env::var("DOCLITE_TABMENU") {
        let i = idx.parse::<usize>().unwrap_or(state.active);
        state.show_tab_menu(i);
    }
    if std::env::var("DOCLITE_PIN").map(|v| v == "1").unwrap_or(false) {
        let i = state.active_index();
        state.docs[i].pinned = true;
    }
    if let Ok(zoom) = std::env::var("DOCLITE_ZOOM") {
        if let Ok(z) = zoom.parse::<f32>() {
            state.set_zoom(z);
        }
    }
    if let Ok(mode) = std::env::var("DOCLITE_MODE") {
        match mode.as_str() {
            "source" => state.set_doc_mode(DocMode::Source),
            "compare" => state.set_doc_mode(DocMode::Compare),
            "reading" => state.set_doc_mode(DocMode::Reading),
            "render" => state.set_doc_mode(DocMode::Render),
            _ => {}
        }
    }
    if let Ok(dialog) = std::env::var("DOCLITE_DIALOG") {
        match dialog.as_str() {
            "about" => state.dialog = Some(Dialog::About),
            "shortcuts" => state.dialog = Some(Dialog::Shortcuts),
            "pagesetup" => state.open_insert(Dialog::PageSetup),
            "export" => state.open_insert(Dialog::Export),
            "mermaid" => state.open_insert(Dialog::InsertMermaid),
            "formula" => state.open_insert(Dialog::InsertFormula),
            "link" => state.open_insert(Dialog::InsertLink),
            "preview" => state.open_print_preview(),
            "print" => state.open_print_settings(),
            "find" => state.find.open = true,
            "docprops" => {
                let id = state.doc().id;
                state.dialog = Some(Dialog::DocProperties(id));
            }
            _ => {}
        }
    }
}

pub struct DocLite;

impl Component for DocLite {
    type State = State;

    fn init(&self) -> State {
        let lang = detect_lang();
        let prefs = load_prefs();
        let ribbon_collapsed = prefs.collapsed;
        let ribbon_group_widths = prefs.widths;
        let ribbon_options = prefs.options;
        let mut state = State {
            docs: Vec::new(),
            active: 0,
            tab_selection: Vec::new(),
            untitled_seq: 0,
            tab: Tab::Home,
            appearance: Appearance::Light,
            lang,
            page: PageSetup::default(),
            // 0.47 defaults: rendered view with paginated pages.
            paginated: true,
            popup: Popup::None,
            tab_menu: None,
            dialog: None,
            hover: None,
            message: t(lang, "就绪").to_string(),
            find: FindState::default(),
            input1: String::new(),
            input2: String::new(),
            grid_pick: (2, 2),
            ribbon_collapsed,
            ribbon_group_widths,
            ribbon_group_natural: Rc::new(RefCell::new(HashMap::new())),
            ribbon_group_min: Rc::new(RefCell::new(HashMap::new())),
            ribbon_resize: None,
            ribbon_options,
            ribbon_menu: None,
            ribbon_last_tab_click: None,
            print: None,
            printers: Vec::new(),
            print_default: String::new(),
            print_printer: String::new(),
            print_copies: "1".to_string(),
            print_range: String::new(),
            print_error: String::new(),
            print_page_count: 0,
            print_from_preview: false,
            print_range_mode: PrintRangeMode::All,
            print_custom_range: String::new(),
            print_current_page: 1,
            print_status: String::new(),
            print_driver: String::new(),
            print_port: String::new(),
            print_location: String::new(),
            print_comment: String::new(),
            print_paper_sources: Vec::new(),
            print_paper_source: 0,
            print_mirror: false,
            print_to_file: false,
            print_duplex: false,
            print_duplex_capable: false,
            print_collate: true,
            print_order: 0,
            print_per_sheet: 1,
            print_separator: false,
            print_fit_to_page: false,
            print_print_what: 0,
            margin_fields: [
                fmt_mm(25.4),
                fmt_mm(25.4),
                fmt_mm(25.4),
                fmt_mm(25.4),
            ],
            paste_mode: crate::model::PasteMode::Rich,
            was_in_table: false,
            view_mode: DocMode::Render,
            split_open: false,
            split_axis: SplitAxis::Vertical,
            split_ratio: DEFAULT_SPLIT,
            compare_split: DEFAULT_COMPARE_SPLIT,
            sync_scroll: true,
            diff_mode: false,
            compare_target: None,
            compare_side: CompareSide::Source,
            compare_source_zoom: 1.0,
            compare_render_zoom: 1.0,
            divider_active: false,
            diff_left: frust::ScrollController::new(),
            diff_right: frust::ScrollController::new(),
            next_doc_id: 1,
            app_icon: frust::ImageSource::decode(include_bytes!("../assets/doclite-48.png")).ok(),
            formula_edit: None,
            formula_focus: frust::FocusHandle::new(),
            mermaid_edit: None,
            mermaid_focus: frust::FocusHandle::new(),
        };
        let sample_name = if lang.is_en() {
            "Sample.md".to_string()
        } else {
            "示例.md".to_string()
        };
        let id = state.alloc_doc_id();
        let mut doc = Doc::new(id, sample_name, SAMPLE_DOC);
        doc.apply_look(state.appearance, &state.page, state.paginated);
        state.docs.push(doc);
        state.apply_paste_mode();
        // Command-line file argument.
        if let Some(arg) = std::env::args().nth(1) {
            let path = PathBuf::from(arg);
            if path.is_file() {
                state.open_path(path);
            }
        }
        apply_demo_hooks(&mut state);
        // Install the Light-neutral theme with the Microsoft YaHei Light UI
        // type scale before the first frame is built.
        state.apply_theme();
        state
    }

    fn build(&self, state: &mut State) -> impl frust::View<State> {
        // The window now exists: replace the RGBA icon winit created with the
        // multi-size icons embedded in the exe, and put them on the window
        // class too, so the Windows 11 taskbar draws the DocLite pen instead
        // of its generic fallback. Retry until the main window is enumerable.
        static TASKBAR_ICON: std::sync::atomic::AtomicBool =
            std::sync::atomic::AtomicBool::new(false);
        if !TASKBAR_ICON.load(std::sync::atomic::Ordering::Relaxed)
            && crate::win::install_taskbar_icon()
        {
            TASKBAR_ICON.store(true, std::sync::atomic::Ordering::Relaxed);
        }
        // Subclass the main window once it exists so `WM_SETCURSOR` can show
        // native diagonal resize cursors at the corners (Frust only models
        // horizontal/vertical resize). Retry until the window is enumerable.
        static RESIZE_CURSOR_HOOK: std::sync::atomic::AtomicBool =
            std::sync::atomic::AtomicBool::new(false);
        if !RESIZE_CURSOR_HOOK.load(std::sync::atomic::Ordering::Relaxed)
            && crate::win::install_resize_cursor_handler()
        {
            RESIZE_CURSOR_HOOK.store(true, std::sync::atomic::Ordering::Relaxed);
        }
        crate::ui::root(state)
    }
}

#[cfg(test)]
mod save_tests {
    use super::*;
    use std::fs;

    fn test_dir(case: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("doclite-save-{}-{case}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        dir
    }

    fn assert_format(doc: &Doc, encoding: &str, bom: bool, eol: &str) {
        assert_eq!(doc.meta.encoding, encoding);
        assert_eq!(doc.meta.bom, bom);
        assert_eq!(doc.meta.eol, eol);
    }

    fn round_trip(encoding: &str, bom: bool, eol: &str, expected: &[u8]) {
        let dir = test_dir(&format!("{encoding}-{bom}-{eol}"));
        let source = dir.join("source.md");
        let copy = dir.join("copy.md");
        crate::export::write_document(&source, "# 原文\n", encoding, bom, eol).unwrap();
        let original = fs::read(&source).unwrap();
        let mut state = DocLite.init();
        state.open_path(source.clone());
        assert_eq!(state.doc().markdown(), "# 原文\n");
        assert_format(state.doc(), encoding, bom, eol);
        state.write_replaced("# 文档\n".into());
        assert!(state.doc().is_dirty());

        // Supply the path selected by Save As, then save again before reopening.
        assert!(state.save_to_path(state.active, copy.clone()));
        assert_eq!(state.doc().path.as_ref(), Some(&copy));
        assert!(!state.doc().is_dirty());
        assert_format(state.doc(), encoding, bom, eol);
        assert_eq!(fs::read(&copy).unwrap(), expected);
        assert!(state.save());
        assert_eq!(fs::read(&copy).unwrap(), expected);
        assert_eq!(fs::read(&source).unwrap(), original);

        state.close_now(state.active);
        state.open_path(copy.clone());
        assert_eq!(state.doc().path.as_ref(), Some(&copy));
        assert_eq!(state.doc().markdown(), "# 文档\n");
        assert_format(state.doc(), encoding, bom, eol);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn save_as_preserves_utf16le_bom_and_crlf() {
        round_trip(
            "utf-16le",
            true,
            "CRLF",
            b"\xff\xfe#\0 \0\x87\x65\x63\x68\r\0\n\0",
        );
    }

    #[test]
    fn save_as_preserves_utf8_bom_and_line_endings() {
        round_trip(
            "utf-8",
            true,
            "LF",
            b"\xef\xbb\xbf# \xe6\x96\x87\xe6\xa1\xa3\n",
        );
        round_trip("utf-8", false, "CRLF", "# 文档\r\n".as_bytes());
    }

    #[cfg(windows)]
    #[test]
    fn save_as_preserves_gb18030_and_crlf() {
        round_trip("gb18030", false, "CRLF", b"# \xce\xc4\xb5\xb5\r\n");
    }

    #[test]
    fn first_save_uses_utf8_without_bom_and_lf() {
        let dir = test_dir("untitled");
        let path = dir.join("new.md");
        let mut state = DocLite.init();
        state.new_blank();
        state.write_replaced("# 文档\n".into());
        assert!(state.doc().path.is_none());
        assert!(state.save_to_path(state.active, path.clone()));
        assert_eq!(state.doc().path.as_ref(), Some(&path));
        assert!(!state.doc().is_dirty());
        assert_eq!(fs::read(&path).unwrap(), "# 文档\n".as_bytes());
        assert!(state.save());
        assert_eq!(fs::read(&path).unwrap(), "# 文档\n".as_bytes());
        state.close_now(state.active);
        state.open_path(path);
        assert_format(state.doc(), "utf-8", false, "LF");
        assert_eq!(state.doc().markdown(), "# 文档\n");
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn failed_save_as_keeps_path_format_and_unsaved_edits() {
        let dir = test_dir("failure");
        let source = dir.join("source.md");
        let original = b"\xef\xbb\xbf# Test\r\n";
        fs::write(&source, original).unwrap();
        let mut state = DocLite.init();
        state.open_path(source.clone());
        state
            .doc_mut()
            .editor
            .execute(frust_markdown_editor::Command::InsertText("x".into()));
        assert!(state.doc().is_dirty());
        let edits = state.doc().markdown();
        assert!(!state.save_to_path(state.active, dir.join("missing/copy.md")));
        assert_eq!(state.doc().path.as_ref(), Some(&source));
        assert_format(state.doc(), "utf-8", true, "CRLF");
        assert!(state.doc().is_dirty());
        assert_eq!(state.doc().markdown(), edits);
        assert_eq!(fs::read(&source).unwrap(), original);
        fs::remove_dir_all(dir).unwrap();
    }
}

#[cfg(test)]
mod open_tests {
    use super::*;
    use frust_markdown_editor::Command;
    use std::fs;

    fn open_fixture(case: &str) -> (State, PathBuf, PathBuf) {
        let dir = std::env::temp_dir().join(format!("doclite-open-{}-{case}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let path = dir.join("甲.md");
        fs::write(&path, b"base\n").unwrap();
        let mut state = DocLite.init();
        state.open_path(path.clone());
        assert_eq!(state.doc().path.as_ref(), Some(&path));
        (state, dir, path)
    }

    fn assert_reopens_dirty_tab(state: &mut State, alias: PathBuf) {
        let original = state.doc().path.clone().unwrap();
        let id = state.doc().id;
        state
            .doc_mut()
            .editor
            .execute(Command::InsertText("draft-".into()));
        state.open_path(alias);
        assert_eq!(state.docs.len(), 1);
        assert_eq!(state.doc().id, id);
        assert_eq!(
            state.doc().path.as_ref().unwrap().as_os_str(),
            original.as_os_str()
        );
        assert_eq!(state.doc().markdown(), "draft-base\n");
        assert!(state.doc().is_dirty());
        assert!(state.doc().editor.can_undo());
        assert_eq!(fs::read(&original).unwrap(), b"base\n");
        assert!(state.save());
        assert_eq!(fs::read(&original).unwrap(), b"draft-base\n");
    }

    #[test]
    fn reopening_through_parent_directory_keeps_the_original_tab() {
        let (mut state, dir, _) = open_fixture("parent");
        fs::create_dir(dir.join("sub")).unwrap();
        assert_reopens_dirty_tab(&mut state, dir.join("sub/.././甲.md"));
        fs::remove_dir_all(dir).unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn reopening_with_different_case_reuses_the_tab_on_case_insensitive_volumes() {
        let (mut state, dir, path) = open_fixture("case");
        let alias = path.with_extension("MD");
        if alias.try_exists().unwrap() {
            assert_reopens_dirty_tab(&mut state, alias);
        } else {
            // On a case-sensitive volume the other spelling names a different file.
            fs::write(&alias, b"other\n").unwrap();
            state.open_path(alias);
            assert_eq!(state.docs.len(), 2);
            assert_eq!(state.doc().markdown(), "other\n");
        }
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn missing_files_match_only_the_original_path() {
        let (mut state, dir, path) = open_fixture("missing");
        let id = state.doc().id;
        state.write_replaced("unsaved\n".into());
        fs::remove_file(&path).unwrap();
        state.new_blank();
        let blank = state.doc().id;
        state.open_path(dir.join("another-missing.md"));
        assert_eq!(state.doc().id, blank);
        state.open_path(path.clone());
        assert_eq!(state.doc().id, id);
        assert!(state.doc().is_dirty());
        assert_eq!(state.doc().markdown(), "unsaved\n");
        assert!(!path.exists());
        assert!(state.save());
        assert_eq!(fs::read(&path).unwrap(), b"unsaved\n");
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn reopening_a_clean_file_keeps_one_editor_for_both_saves() {
        let (mut state, dir, path) = open_fixture("save");
        let id = state.doc().id;
        state.open_path(path.clone());
        assert_eq!(state.docs.len(), 1);
        assert_eq!(state.doc().id, id);

        state
            .doc_mut()
            .editor
            .execute(Command::InsertText("first-".into()));
        assert!(state.save());
        assert_eq!(fs::read(&path).unwrap(), b"first-base\n");
        state.open_path(path.clone());
        assert!(state.doc().editor.can_undo());
        state
            .doc_mut()
            .editor
            .execute(Command::InsertText("second-".into()));
        assert!(state.save());
        assert_eq!(fs::read(&path).unwrap(), b"first-second-base\n");
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn reopening_activates_dirty_tab_without_confusing_same_name_in_another_directory() {
        let (mut state, dir, path) = open_fixture("activate");
        let id = state.doc().id;
        state
            .doc_mut()
            .editor
            .execute(Command::InsertText("draft-".into()));
        let other = dir.join("other").join("甲.md");
        fs::create_dir(dir.join("other")).unwrap();
        fs::write(&other, b"other\n").unwrap();
        state.open_path(other.clone());
        assert_eq!(state.doc().path.as_ref(), Some(&other));
        assert_eq!(state.doc().markdown(), "other\n");
        state.set_doc_mode(DocMode::Reading);
        state.click_doc_tab(state.active, true);
        state.popup = Popup::File;

        state.open_path(path.clone());
        assert_eq!(state.docs.len(), 2);
        assert_eq!(state.doc().id, id);
        assert_eq!(state.doc().markdown(), "draft-base\n");
        assert!(state.doc().is_dirty());
        assert!(state.doc().editor.can_undo());
        assert_eq!(state.doc().mode, DocMode::Reading);
        assert!(state.doc().editor.is_read_only());
        assert!(state.tab_selection.is_empty());
        assert_eq!(state.popup, Popup::None);
        assert_eq!(fs::read(&path).unwrap(), b"base\n");
        assert_eq!(fs::read(&other).unwrap(), b"other\n");
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn mixed_selection_keeps_unsaved_edits_and_opens_new_file_in_either_order() {
        for reverse in [false, true] {
            let (mut state, dir, a) = open_fixture(if reverse { "ba" } else { "ab" });
            let id = state.doc().id;
            state.write_replaced("draft\n".into());
            let b = dir.join("乙.md");
            fs::write(&b, b"new\n").unwrap();
            let mut paths = vec![a.clone(), b.clone()];
            if reverse {
                paths.reverse();
            }
            state.open_paths(paths);

            assert_eq!(state.docs.len(), 2);
            let original = &state.docs[state.doc_index_by_id(id).unwrap()];
            assert_eq!(original.path.as_ref(), Some(&a));
            assert!(original.is_dirty());
            assert_eq!(original.markdown(), "draft\n");
            let new_doc = state
                .docs
                .iter()
                .find(|doc| doc.path.as_ref() == Some(&b))
                .unwrap();
            assert_eq!(new_doc.markdown(), "new\n");
            assert_eq!(fs::read(&a).unwrap(), b"base\n");
            assert_eq!(fs::read(&b).unwrap(), b"new\n");
            fs::remove_dir_all(dir).unwrap();
        }
    }
}
