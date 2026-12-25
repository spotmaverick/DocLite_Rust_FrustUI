# DocLite（小文 Doc Lite）

DocLite 是一款面向 Windows 的 **Rust 原生 Markdown 桌面编辑器**：以 Markdown 为源文件，提供接近 Word / WPS 的浏览、排版、绘图、打印与导出体验。

项目界面与交互对标 Electron + ProseMirror 版 DocLite 0.47，原版代码库见 [github.com/spotmaverick/DocLite](https://github.com/spotmaverick/DocLite)。当前仓库已迁移到 **FrustUI** 原生实现，版本号后缀 `f` 表示 FrustUI 架构；当前版本为 `0.55.0-f`。
<img width="1920" height="1007" alt="image" src="https://github.com/user-attachments/assets/9d65159c-cb80-4834-a8df-ece1c184bb73" />

## 功能特性

### 视图与编辑

- **四种视图**：渲染、源码、对照、阅读；渲染、源码、对照、阅读均支持缩放。
- **多文件页签**：新建 / 打开 / 保存 / 另存为、未保存标记；支持按住左键拖动页签调整顺序；按住 `Ctrl` 选择多个页签后，最后选中的两个页签激活时可在【视图】中使用【差异】进行对比；页签右键菜单。
- **分屏与对照**：左右 / 上下分屏、可拖动分隔条；对照模式支持两篇文档同步滚动、只读差异高亮、独立缩放（鼠标移到某一栏后 `Ctrl + 滚轮` 只缩放该栏）。
- **渲染差异**：对照模式的差异对比按块级 LCS 对齐，左右两侧均按实际渲染样式显示（标题、列表、表格、公式、Mermaid、代码高亮、加粗等），差异行带高亮底色与占位对齐。
- **Word / WPS 风格界面**：自定义标题栏、文件菜单、功能区、查找栏、状态栏与对话框；功能区支持分组宽度拖动、按钮随宽度自适应重排、折叠与右键布局设置，并自动保存偏好。
- **分页与连续模式**：
  - 支持纸张尺寸、方向、页边距等页面设置，分页与打印均按页面设置计算。
  - 渲染模式分页后保持可编辑，输入、删除、撤销和选区均在原文档上完成，分页结果实时更新。
  - 连续模式与分页模式保持一致的纸张外观，只是显示为连续不断的纸张。
  - 分页模式下双击两页之间的空白，可隐藏页间空白及上下页边距内的空白：上一页下边距下方保留 **3 mm**，下一页上边距上方保留 **3 mm**，两页以细分隔线相接；再次双击分隔线恢复完整页边距与页间空白。
  - 每页内容区四角显示页边距角标；【分页】关闭或源码模式下不显示边距标识。
- **主题与语言**：浅色、深色、护眼、跟随系统四种外观；中文 / English 界面，可跟随系统语言；界面与文档排版使用系统字体（微软雅黑 / 微软雅黑 Light），无需外置字体文件。

### Markdown 与富内容

- **Markdown 编辑**：标题 1–6、正文、引用、无序 / 有序 / 嵌套列表、加粗、斜体、删除线、行内代码、上标、下标、链接、图片、分割线与表格；支持文档级撤销 / 重做。
- **表格**：按渲染版式显示与就地编辑，支持插入 / 删除行列、列对齐与删除表格；【表格工具】上下文标签。
- **代码块**：使用 `syntect` 语法高亮，代码块带格式颜色；源码模式对不同层级与标识进行彩色渲染，便于查看 Markdown 结构。
- **LaTeX 公式**：支持行内 `$...$` 与公式块 `$$...$$`，也可通过【插入】添加；支持分式、根号、上下标、大型运算符、希腊字母与常用符号；公式可在弹窗中编辑并调节显示大小，无效源码给出错误提示；内嵌 KaTeX 三款字体（Main-Regular、Math-Italic、Size2-Regular），单文件发布不依赖外置 `fonts` 目录。
- **Mermaid 图形**：原生渲染流程图、时序图，颜色随主题变化；支持弹窗编辑、实时预览与大小调节。
- **查找与替换**：支持区分大小写、全字匹配、上一个 / 下一个、替换与全部替换。
- **粘贴模式**：保留格式（HTML → Markdown）、纯文本、Markdown、图片；支持拖放文件打开。
- **本地图片**：支持本地 / 网络图片；导出时嵌入本地图片。

### 打印与导出

- **应用内打印**：不调用 WPS / 外部办公套件；自带打印设置界面（打印机选择、份数、页码范围、调用所选打印机驱动属性），确认后通过 Windows GDI 直接发送打印任务。
- **按渲染结果导出**：支持 HTML、PDF、DOCX、DOC、WPS、TXT；导出时尽量保持屏幕渲染结果，包括字体、字号、缩进、布局、行距、图片、表格、公式与 Mermaid 图形。
- **Word 友好输出**：DOCX 中表格导出为原生 Word 表格；公式与 Mermaid 图在导出文件中保持 **透明背景**（不留下额外底色）。
- **命令行导出**：

```powershell
.\target\release\doclite.exe --export pdf .\input.md .\output.pdf
```

支持的导出类型：`html`、`print-html`、`docx`、`doc`、`rtf`、`wps`、`txt`、`pdf`；省略输出路径时默认输出到输入文件同目录。

## 技术栈

| 层级 | 选型 |
| --- | --- |
| 语言 / 构建 | Rust 2024 edition、Cargo；release 采用 `opt-level = "z"`、LTO、`codegen-units = 1`、`panic = "immediate-abort"`、`strip`，并通过 `build-std` 的 `optimize_for_size` 压缩体积 |
| GUI 框架 | **FrustUI**（`frust-ui = 0.6.8`，GPU 渲染管线；本地补丁 `frust-gpu 0.6.8`） |
| Markdown 编辑内核 | `frust-markdown-editor = 0.5.0` + `markdown-editor-core = 0.2.0`（本地 `vendor/` 补丁） |
| 代码高亮 | `syntect`（通过 `frust-markdown-editor` 的 `syntect` feature 启用） |
| 公式 / 图形 | 内置 LaTeX 公式渲染器 + 内嵌 KaTeX 字体；`mermaid-rust = 1.0.2`（`flowchart`、`sequence`） |
| Windows 集成 | Win32 GDI 直连打印、`CF_HTML` 剪贴板读取、多尺寸窗口 / 类图标与任务栏图标、`winres` 版本与图标资源 |
| 其他依赖 | `rfd = 0.17` 文件对话框、`image = 0.25.10`（PNG） |
| 打包 | PowerShell 打包脚本 + NSIS 3.x 按用户安装包 + 绿色版 ZIP；单文件 exe 约 8.7 MB |

> 说明：当前构建入口为 `frust_app/`（FrustUI 原生实现），不依赖 Electron 或其它 UI 运行时。仓库中的 `app/` 是早期原型代码，仅作历史对照保留，不参与当前构建。

## 构建与运行

环境要求：

- Windows 10 / 11
- Rust 工具链（edition 2024；本项目使用 `rustc 1.100.1` 验证）
- `rust-src` 组件：`rustup component add rust-src`
- Release 配置使用 `build-std` 与 `panic-immediate-abort`，需要设置 `RUSTC_BOOTSTRAP=1`

```powershell
cd frust_app

$env:RUSTC_BOOTSTRAP = "1"
cargo build --release

# 运行
.\target\release\doclite.exe
```

Release 构建中启用了 `--remap-path-prefix` 清理源码路径信息、链接器 `OPT:REF` / `OPT:ICF` 与符号剥离，生成无控制台窗口的单文件 `doclite.exe`。

### 打包 Windows 安装版与绿色版

```powershell
powershell -ExecutionPolicy Bypass -File scripts\package-windows.ps1
```

脚本从 `frust_app/Cargo.toml` 读取版本号，在 `dist/` 下生成：

- `DocLite-<version>-setup.exe`：NSIS 按用户安装版（安装到 `%LOCALAPPDATA%\Programs\DocLite`）
- `DocLite-<version>-portable.zip`：绿色版（解压后直接运行 `DocLite.exe`）

如需跳过编译、直接打包已有的 release 可执行文件：

```powershell
powershell -ExecutionPolicy Bypass -File scripts\package-windows.ps1 `
  -SkipBuild -ExePath .\target\release\doclite.exe
```

## 目录结构

```text
frust_app/                    当前 FrustUI 版本（主构建入口）
  src/
    main.rs                   入口、Windows 图标资源、命令行导出
    app.rs                    应用状态、文档与页签模型、打印/导出入口、偏好设置
    ui.rs                     标题栏、功能区、工作区、查找栏、状态栏与对话框
    model.rs                  页面设置、文档/页签/对话框数据模型
    theme.rs                  浅色/深色/护眼/系统主题与编辑器样式映射
    i18n.rs                   中英文界面文案
    icons.rs                  Lucide 风格线性图标
    markdown.rs               Markdown 解析与渲染辅助
    formula.rs                LaTeX 公式原生渲染
    mermaid.rs                Mermaid 图形原生渲染（mermaid-rust）
    renderers.rs              公式 / Mermaid BlockRenderer 与 syntect 高亮器
    diff.rs                   对照模式块级差异（LCS 对齐）
    paste.rs / htmlmd.rs      粘贴模式与 HTML → Markdown 转换
    print.rs                  应用内打印设置与 GDI 打印
    export.rs / export_rich.rs 渲染结果导出（HTML/PDF/DOCX/RTF/DOC/WPS/TXT）
    win.rs                    Win32 辅助（窗口尺寸、CF_HTML 剪贴板）
  assets/                     应用图标与内嵌 KaTeX 字体
  installer/doclite.nsi       NSIS 安装脚本
  .cargo/config.toml          发布构建配置（remap-path-prefix、build-std）
  build.rs                    Windows 图标与版本资源
vendor/                       本地补丁依赖
  frust-gpu-0.6.8/
  frust-markdown-editor-0.5.0/
  markdown-editor-core-0.2.0/
scripts/package-windows.ps1   安装版 / 绿色版打包脚本
app/                          早期原型（历史保留，不参与当前构建）
reference/                    0.47 界面参考图
checks/                       对照检查素材
```

## 版本规范

- 版本号以 `frust_app/Cargo.toml` 为准，并同步到 `frust_app/Cargo.lock` 与 `frust_app/src/app.rs` 的 `APP_VERSION`。
- 后缀 `f` 表示 FrustUI 架构实现；每次功能或修正发布都会递增版本号，不复用旧版本号。
- 示例：`0.54.0-f` → `0.54.1-f`，打包脚本自动使用该版本生成安装版与绿色版文件名。
