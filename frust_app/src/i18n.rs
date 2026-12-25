//! Chinese / English interface strings (the zh text is the key, as in the
//! Electron 0.47 `i18n.ts` dictionary).

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Lang {
    Zh,
    En,
}

impl Lang {
    pub fn is_en(self) -> bool {
        matches!(self, Lang::En)
    }

    /// Label shown on the language picker in the ribbon tab row. 0.47
    /// intentionally reverses it: the Chinese UI shows "Languange" and the
    /// English UI shows "语言".
    pub fn picker_label(self) -> &'static str {
        match self {
            Lang::Zh => "Languange",
            Lang::En => "语言",
        }
    }
}

/// System locale → zh in Greater China, en otherwise.
pub fn detect_lang() -> Lang {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        if let Ok(out) = std::process::Command::new("powershell")
            .args([
                "-NoProfile",
                "-Command",
                "(Get-Culture).Name; (Get-UICulture).Name",
            ])
            .creation_flags(CREATE_NO_WINDOW)
            .output()
        {
            let s = String::from_utf8_lossy(&out.stdout).to_lowercase();
            if s.contains("zh") {
                return Lang::Zh;
            }
            if !s.trim().is_empty() {
                return Lang::En;
            }
        }
        Lang::Zh
    }
    #[cfg(not(windows))]
    {
        Lang::Zh
    }
}

pub fn t(lang: Lang, zh: &'static str) -> &'static str {
    if lang == Lang::Zh {
        return zh;
    }
    en(zh).unwrap_or(zh)
}

fn en(zh: &str) -> Option<&'static str> {
    Some(match zh {
        // chrome
        "文件" => "File",
        "开始" => "Home",
        "插入" => "Insert",
        "视图" => "View",
        "帮助" => "Help",
        "表格工具" => "Table tools",
        "打开" | "打开…" => "Open",
        "打开一个或多个文件" => "Open one or more files",
        "保存" => "Save",
        "另存为…" => "Save As…",
        "撤销" => "Undo",
        "重做" => "Redo",
        "未命名" => "Untitled",
        // ribbon right-click menu
        "显示功能区" => "Show ribbon",
        "显示功能区按钮名" => "Show command labels",
        "显示功能分组名" => "Show group labels",
        "功能区按钮居中" => "Center ribbon commands",
        "功能区自动折叠" => "Auto-hide ribbon",
        "锁定显示不自动折叠" => "Keep ribbon visible (no auto-hide)",
        "布局方案" => "Layout",
        "标准" => "Standard",
        "紧凑" => "Compact",
        "两行" => "Two-row",
        "分组顺序" => "Group order",
        "默认" => "Default",
        "编辑优先" => "Edit first",
        "样式优先" => "Styles first",
        "右键功能区可再次打开设置会自动保存" => {
            "Right-click the ribbon to reopen this menu. Settings are saved automatically."
        }
        "示例" => "Sample",
        "切换外观" => "Switch appearance: Light → Dark → Eye care → System",
        "最小化" => "Minimize",
        "最大化还原" => "Maximize / Restore",
        "关闭" => "Close",
        "关闭窗口" => "Close window",
        "隐藏功能区" => "Hide ribbon",
        "展开功能区" => "Expand ribbon",
        "打开的文档" => "Open documents",
        "新建 Markdown 文件" => "New Markdown file",
        "更多新建选项" => "More new-file options",
        "新建文件" => "New file",
        "打开文件" => "Open file",
        "关闭当前页签" => "Close current tab",
        // file menu
        "新建" => "New",
        "导出为…" => "Export as…",
        "打印预览" => "Print preview",
        "打印" => "Print",
        "页面设置…" => "Page setup…",
        "退出" => "Exit",
        // groups
        "剪贴板" => "Clipboard",
        "编辑" => "Edit",
        "查找" => "Find",
        "字体" => "Font",
        "段落" => "Paragraph",
        "样式" => "Styles",
        "模式" => "Mode",
        "页面" => "Page",
        "分屏" => "Split",
        "显示" => "Appearance",
        "输出" => "Output",
        "缩放" => "Zoom",
        "版本" => "Version",
        "粘贴模式" => "Paste mode",
        "保留格式" => "Keep formatting",
        "纯文本" => "Plain text",
        "图片" => "Image",
        "替换" => "Replace",
        "加粗" => "Bold",
        "斜体" => "Italic",
        "删除线" => "Strikethrough",
        "行内代码" => "Inline code",
        "上标" => "Superscript",
        "下标" => "Subscript",
        "项目符号" => "Bullets",
        "编号" => "Numbering",
        "减少缩进" => "Decrease indent",
        "增加缩进" => "Increase indent",
        "左对齐" => "Align left",
        "居中" => "Center",
        "右对齐" => "Align right",
        "两端对齐" => "Justify",
        "对齐" => "Alignment",
        "大小" => "Size",
        "重置" => "Reset",
        "公式编辑" => "Formula editor",
        "图形编辑" => "Diagram editor",
        "输入会实时更新正文语法错误时节点处会显示红框提示" => {
            "Typing updates the document live. A red border marks a syntax error."
        }
        "引用" => "Quote",
        "正文" => "Normal",
        "标题1" => "Heading 1",
        "标题2" => "Heading 2",
        "标题3" => "Heading 3",
        "标题4" => "Heading 4",
        "标题5" => "Heading 5",
        "标题6" => "Heading 6",
        "链接" => "Link",
        "表格" => "Table",
        "公式" => "Formula",
        "代码块" => "Code block",
        "分割线" => "Divider",
        "Mermaid" => "Mermaid",
        "渲染" => "Render",
        "源码" => "Source",
        "对照" => "Compare",
        "阅读" => "Reading",
        "分页" => "Pagination",
        "页面设置" => "Page setup",
        "垂直" => "Vertical",
        "水平" => "Horizontal",
        "同步" => "Sync",
        "浅色" => "Light",
        "深色" => "Dark",
        "跟随系统" => "System",
        "护眼" => "Eye care",
        "导出" => "Export",
        "缩小" => "Zoom out",
        "放大" => "Zoom in",
        "快捷键" => "Shortcuts",
        "关于小文" => "About Doc Lite",
        // hints
        "渲染、源码、对照、阅读均支持缩放。对照模式将鼠标移到某一栏后，可用 Ctrl+滚轮单独缩放该栏。"
        | "渲染源码对照阅读均支持缩放对照模式将鼠标移到某一栏后可用Ctrl滚轮单独缩放该栏" => {
            "Render, Source, Compare and Reading all support zoom. In Compare mode, move the pointer over a pane and use Ctrl + wheel to zoom that pane independently."
        }
        "Mermaid 支持流程、时序、甘特等图；公式支持行内 $…$ 与公式块 $$…$$，也可从插入页签插入。" => {
            "Mermaid supports flow, sequence and Gantt diagrams; formulas work inline as $…$ or as blocks $$…$$. You can also insert them from the Insert tab."
        }
        "Markdown 优先，Word 式操作；支持 Mermaid、公式、上下标与多格式导出。作者信息见关于小文。" => {
            "Markdown-first editing with Word-style commands. Mermaid, formulas, super/subscripts and multiple export formats are supported. See About Doc Lite for author information."
        }
        // table tools
        "插入行" => "Insert row",
        "插入列" => "Insert column",
        "删除行" => "Delete row",
        "删除列" => "Delete column",
        "列左对齐" => "Align column left",
        "列居中" => "Center column",
        "列右对齐" => "Align column right",
        "删除表格" => "Delete table",
        "上方插入行" => "Insert row above",
        "下方插入行" => "Insert row below",
        "删除当前行" => "Delete row",
        "左侧插入列" => "Insert column left",
        "右侧插入列" => "Insert column right",
        "删除当前列" => "Delete column",
        // status
        "就绪" => "Ready",
        "只读阅读" => "Read-only",
        "未保存" => "Unsaved",
        "编辑中" => "Editing",
        "字数" => "Words",
        "字符数" => "Characters",
        "所选字数" => "Selected words",
        "所选字符数" => "Selected characters",
        "边距" => "Margins",
        "分页状态" => "Paginated",
        "连续" => "Continuous",
        "渲染模式" => "Render mode",
        "源码模式" => "Source mode",
        "对照模式" => "Compare mode",
        "阅读模式" => "Reading mode",
        "源码编辑" => "Source editing",
        "源码对照" => "Source compare",
        "差异对比" => "Diff compare",
        "就绪状态" => "Ready",
        // find bar
        "查找与替换" => "Find and replace",
        "查找内容" => "Find text",
        "上一个" => "Previous",
        "下一个" => "Next",
        "区分大小写" => "Match case",
        "全字匹配" => "Whole word",
        "关闭查找" => "Close find",
        "替换为" => "Replace with",
        "替换内容" => "Replacement text",
        "全部替换" => "Replace all",
        // dialogs
        "取消" => "Cancel",
        "确定" => "OK",
        "不保存" => "Don't save",
        "知道了" => "Got it",
        "应用" => "Apply",
        "恢复默认" => "Restore defaults",
        "插入链接" => "Insert link",
        "插入图片" => "Insert image",
        "插入 Mermaid 图" => "Insert Mermaid diagram",
        "插入公式" => "Insert formula",
        "导出文档" => "Export document",
        "链接地址" => "Link address",
        "图片地址" => "Image address",
        "替代文字" => "Alt text",
        "Mermaid 源码" => "Mermaid source",
        "LaTeX 公式" => "LaTeX formula",
        "作为独立公式块否则插入行内公式" => {
            "Insert as a display formula block (otherwise inline)"
        }
        "示例：E = mc^2, \\frac{a}{b}, \\sum_{i=1}^{n} i。" => {
            "Example: E = mc^2, \\frac{a}{b}, \\sum_{i=1}^{n} i."
        }
        "Word 文档 (.docx)" => "Word document (.docx)",
        "保留标题、列表、表格与基础样式" => "Keeps headings, lists, tables and basic styling",
        "Word 97-2003 (.doc)" => "Word 97-2003 (.doc)",
        "RTF 兼容格式，Word / WPS 可直接打开" => "RTF-compatible format; opens directly in Word / WPS",
        "PDF (.pdf)" => "PDF (.pdf)",
        "A4 版式，保留当前排版与图形" => "A4 layout; keeps the current layout and graphics",
        "纯文本 (.txt)" => "Plain text (.txt)",
        "去掉 Markdown 标记后的正文" => "Body text with Markdown markup removed",
        // page setup
        "页面设置标题" => "Page setup",
        "版心" => "Text area",
        "分页与打印按这套页面设置计算。" => "Pagination and printing use these page settings.",
        "纸张" => "Paper",
        "纸张尺寸" => "Paper size",
        "方向" => "Orientation",
        "页面方向" => "Page orientation",
        "纵向" => "Portrait",
        "横向" => "Landscape",
        "页边距 (mm)" => "Margins (mm)",
        "上" => "Top",
        "下" => "Bottom",
        "左" => "Left",
        "右" => "Right",
        "页面设置默认作为本机个人偏好保存，不写入 Markdown 文件；不同文档共用同一套页面设置。" => {
            "Page settings are saved as a local preference and are not written into the Markdown file. All documents share the same page setup."
        }
        // about
        "关于小文 DocLite" => "About Doc Lite",
        "轻量、专注、Word 风格的 Markdown 桌面编辑器" => {
            "A lightweight, focused, Word-style Markdown desktop editor"
        }
        "作者" => "Authors",
        "王冠" => "Wang Guan",
        "张熠" => "Zhang Yi",
        "说明" => "Description",
        "以 Markdown 为原文，提供接近 Word 的浏览、排版、绘图与打印体验。" => {
            "Markdown stays the source, with a browsing, layout, diagramming and printing experience close to Word."
        }
        "保留作者署名权" => "Author attribution reserved",
        "打印预览 / PDF 导出" => "Print preview / PDF export",
        "打印预览标题" => "Print preview",
        // language menu
        "语言" => "Language",
        "中文" => "中文",
        "English" => "English",
        "切换到英文界面" => "Switch to English",
        "切换到中文界面" => "Switch to Chinese",
        "跟随系统语言" => "Follow system",
        "多文件版" => "Multi-file edition",
        "关闭分屏" => "Close split",
        "源码 / 渲染" => "Source / Render",
        "请先保存文档" => "Save the document first",
        "打开失败" => "Open failed",
        "保存失败" => "Save failed",
        "正在导出…" => "Exporting…",
        "已导出" => "Exported",
        "已保存" => "Saved",
        "已打开" => "Opened",
        "新建文档" => "New document",
        "已关闭" => "Closed",
        "已选择一个文件" => "One file selected",
        "已选择两个文件" => "Two files selected — click Diff to compare",
        "未找到" => "No matches",
        "替换完成" => "Replaced",
        "当前文档有未保存的更改，继续操作将丢失这些更改。确定继续吗？" => {
            "The current document has unsaved changes. Continuing will discard them. Continue?"
        }
        "快捷键说明" => {
            "Shortcuts: Ctrl/Cmd+S save, Ctrl/Cmd+O open, Ctrl/Cmd+F find, Ctrl/Cmd+H replace, Ctrl+B bold, Ctrl+I italic, Ctrl+Z undo, Ctrl+Y redo; Ctrl + wheel zooms inside a view."
        }
        "请输入 Mermaid 源码。" => "Enter Mermaid source.",
        "请输入 LaTeX 公式。" => "Enter a LaTeX formula.",
        "支持流程图、时序图、甘特图等 Mermaid 语法；插入后可在渲染模式直接看到图形。" => {
            "Supports flowcharts, sequence diagrams, Gantt charts and more. After inserting, the diagram appears directly in Render mode."
        }
        "双击展开页间空白" => "Double-click to show page gap",
        // split / compare / paste details (0.47)
        "差异" => "Diff",
        "左侧文档" => "Left document",
        "右侧文档" => "Right document",
        "跟随当前文档" => "Follow active document",
        "无差异" => "No differences",
        "当前文档" => "Current document",
        "阅读预览" => "Reading preview",
        "Markdown源码" => "Markdown source",
        "分屏 · 双栏可编辑" => "Split · dual editable panes",
        "分屏 · 阅读预览" => "Split · reading preview",
        "对照模式始终分屏" => "Compare mode is always split",
        "同一文件分成两个窗格，独立滚动" => {
            "Split the same file into two independently scrolling panes"
        }
        "左右分屏，两个窗格独立滚动" => "Split left / right; panes scroll independently",
        "上下分屏，两个窗格独立滚动" => "Split top / bottom; panes scroll independently",
        "左右排列，两篇文档同步滚动" => "Side by side; both documents scroll together",
        "上下排列，两篇文档同步滚动" => "Stacked; both documents scroll together",
        "仅对照模式支持同步滚动；非对照分屏始终独立滚动" => {
            "Scroll sync works in compare mode only; the split view always scrolls independently"
        }
        "仅对照模式支持同步滚动" => "Scroll sync is available in compare mode only",
        "开启 / 关闭左右文档的滚动同步" => "Toggle scroll sync between the two documents",
        "仅对照模式支持差异高亮" => "Diff highlighting is available in compare mode only",
        "高亮显示左右两篇文档的块级差异；开启后左右两栏为只读" => {
            "Highlight block-level differences between the two documents; both panes become read-only"
        }
        "高亮显示两侧差异" => "Highlight differences between the panes",
        "开启 / 关闭两栏滚动同步" => "Toggle scroll sync between the panes",
        "选择左侧文档" => "Choose left document",
        "选择右侧文档" => "Choose right document",
        "选择要固定到右侧的文档" => "Pin a document to the right pane",
        "拖动调整两栏大小" => "Drag to resize the panes",
        "已开启同步滚动" => "Scroll sync on",
        "已关闭同步滚动" => "Scroll sync off",
        "保留网页 / Word 样式" => "Keep web / Word styles",
        "只保留文字与换行" => "Keep text and line breaks only",
        "把源码解析为标题、列表等" => "Parse the source into headings, lists and more",
        "把剪贴板图片插入正文" => "Insert the clipboard image into the text",
        // in-app print settings (0.49.0-i)
        "打印设置" => "Print settings",
        "文档" => "Document",
        "共" => "Total",
        "页" => "pages",
        "打印机" => "Printer",
        "份数" => "Copies",
        "页码范围" => "Pages",
        "全部（如 1-3,5）" => "All (e.g. 1-3,5)",
        "刷新" => "Refresh",
        "未找到打印机，请先在系统中安装打印机" => {
            "No printer found. Install a printer in the system first."
        }
        "打印将使用当前页面设置，可在页面设置中调整纸张与页边距。" => {
            "Printing uses the current page setup; adjust paper and margins in Page setup."
        }
        "打印任务已发送" => "Print job sent",
        "份数应为 1–99" => "Copies must be between 1 and 99",
        _ => return None,
    })
}