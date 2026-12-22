#![windows_subsystem = "windows"]

use std::cell::RefCell;
use std::collections::HashSet;
use std::env;
use std::fs;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::rc::Rc;
use std::sync::mpsc;
use std::sync::OnceLock;
use std::time::Duration;

use windui::prelude::*;

mod model;

use model::{
    backup_name_local, compute_marks, derive_paths, parse, serialize_user, AppConfig, Entry, Kind,
    Mark,
};

type Shared = Rc<RefCell<State>>;

const FS: f32 = 16.0;
const ROW_H: i32 = 30;
const BLANK_H: i32 = 12;
/// 注释折行估算时使用的可用文本宽度（列宽 − 滚动条留白），宁可高估也不裁字。
const TEXT_W: i32 = 520;
/// 左列注释行距 1.5 倍字高（16px → 24px），右列保持 1.1 倍（约 20px）。
const LINE_H_LEFT: i32 = 24;
const LINE_H_RIGHT: i32 = 20;
const APP_TITLE: &str = "WindInput用户配置工具";
const APP_VERSION: &str = "v0.5.1";
const APP_ICON_PNG: &[u8] = include_bytes!("../assets/app-icon.png");
static APP_ICON_BASE: OnceLock<WindowIcon> = OnceLock::new();

/// 从压缩 PNG 解码出 256px 基图，再按平台要求的物理像素重采样。
/// 这样标题栏、任务栏与 Alt-Tab 各自拿到清晰的一档，不依赖系统缩放。
fn app_icon_at(px: u32) -> WindowIcon {
    let base = APP_ICON_BASE.get_or_init(|| {
        let img = Image::from_png_bytes(APP_ICON_PNG).expect("内置齿轮图标 PNG 解码失败");
        WindowIcon::from_image(&img).expect("内置齿轮图标转换失败")
    });
    let size = px.max(1);
    if size == base.width() {
        return base.clone();
    }

    let bw = base.width() as usize;
    let bh = base.height() as usize;
    let src = base.rgba();
    let mut out = Vec::with_capacity(size as usize * size as usize * 4);
    for y in 0..size as usize {
        let y0 = y * bh / size as usize;
        let y1 = ((y + 1) * bh).div_ceil(size as usize);
        for x in 0..size as usize {
            let x0 = x * bw / size as usize;
            let x1 = ((x + 1) * bw).div_ceil(size as usize);
            let count = ((x1 - x0) * (y1 - y0)) as u32;
            let mut a_sum = 0u32;
            let mut r_sum = 0u32;
            let mut g_sum = 0u32;
            let mut b_sum = 0u32;
            for sy in y0..y1 {
                for sx in x0..x1 {
                    let i = (sy * bw + sx) * 4;
                    let a = src[i + 3] as u32;
                    a_sum += a;
                    r_sum += src[i] as u32 * a;
                    g_sum += src[i + 1] as u32 * a;
                    b_sum += src[i + 2] as u32 * a;
                }
            }
            if let (Some(r), Some(g), Some(b), Some(a)) = (
                r_sum.checked_div(a_sum),
                g_sum.checked_div(a_sum),
                b_sum.checked_div(a_sum),
                a_sum.checked_div(count),
            ) {
                out.extend_from_slice(&[r as u8, g as u8, b as u8, a as u8]);
            } else {
                out.extend_from_slice(&[0, 0, 0, 0]);
            }
        }
    }
    WindowIcon::from_rgba(size, size, out).expect("重采样后的图标尺寸有效")
}

const C_KEY: Color = Color::hex(0x569CD6);
const C_VAL: Color = Color::hex(0xCE9178);
const C_COMMENT: Color = Color::hex(0x6A9955);
const C_SECTION: Color = Color::hex(0xC586C0);
const C_PUNCT: Color = Color::hex(0x9A9A9A);
const C_OVER: Color = Color::hex(0xD7BA7D);
const C_CHANGED: Color = Color::hex(0xF14C4C);
const C_SEL_LIGHT: Color = Color::hex(0xDCEAF7);
const C_SEL_DARK: Color = Color::hex(0x2D4F6E);

fn sel_bg(ui: UiSignals) -> Color {
    if ui.theme_dark.get() {
        C_SEL_DARK
    } else {
        C_SEL_LIGHT
    }
}

/// 估算一个字符的显示宽度：ASCII 半角、CJK/全角按一个字宽。
fn char_w(c: char) -> f32 {
    if c.is_ascii() {
        FS * 0.56
    } else if (c as u32) >= 0x1100 {
        FS
    } else {
        FS * 0.75
    }
}

/// 估算文本在给定列宽下会折成几行。用于给注释行设定显式高度，
/// 这样滚动位置可以按真实行高累加，而不是按固定行高猜。
fn wrap_lines(text: &str) -> usize {
    let mut lines = 1usize;
    let mut x = 0.0f32;
    for c in text.chars() {
        if c == '\n' {
            lines += 1;
            x = 0.0;
            continue;
        }
        let w = char_w(c);
        if x > 0.0 && x + w > TEXT_W as f32 {
            lines += 1;
            x = w;
        } else {
            x += w;
        }
    }
    lines.max(1)
}

/// 行高：键/段头固定，注释按折行数计算（单行 = 24px，约 1.5 倍字高），空行最矮。
fn row_height(kind: Kind, text: &str, is_key: bool, line_h: i32) -> i32 {
    if is_key || kind == Kind::Section || kind == Kind::ArraySection {
        ROW_H
    } else if kind == Kind::Blank {
        BLANK_H
    } else {
        ((wrap_lines(text) as i32) * line_h).max(ROW_H)
    }
}

/// 累加目标行之前所有行的高度，得到精确的滚动偏移。
fn scroll_left_to(rows: &[LeftRow], idx: usize) -> i32 {
    let y: i32 = rows.iter().take(idx).map(|r| r.h).sum();
    (y - 60).max(0)
}

fn scroll_right_to(rows: &[RightRow], idx: usize) -> i32 {
    let y: i32 = rows.iter().take(idx).map(|r| r.h).sum();
    (y - 60).max(0)
}

/// 非键行（注释/段头/空行）点击时，取附近最近的键路径。
fn nearby_key_path_right(rows: &[RightRow], id: usize) -> Option<String> {
    let i = rows.iter().position(|r| r.id == id)?;
    rows[i..]
        .iter()
        .chain(rows[..i].iter().rev())
        .find(|r| r.kind == Kind::Key)
        .map(|r| r.path.clone())
}

fn nearby_key_path_left(rows: &[LeftRow], id: usize) -> Option<String> {
    let i = rows.iter().position(|r| r.id == id)?;
    rows[i..]
        .iter()
        .chain(rows[..i].iter().rev())
        .find(|r| r.is_key)
        .map(|r| r.path.clone())
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Side {
    Left,
    Right,
}

/// 键盘 PageUp/PageDown/Up/Down 当前作用在哪一列（点过哪列的行就跟到哪列）。
#[derive(Clone, Copy, PartialEq, Eq)]
enum ActiveCol {
    Tree,
    Left,
    Right,
}

/// 顶部三行路径输入框各自的角色：「…」按钮的行为按此区分。
#[derive(Clone, Copy, PartialEq, Eq)]
enum PathKind {
    Exe,
    Default,
    User,
}

fn path_matches(cur: &Option<PathBuf>, text: &str) -> bool {
    match cur {
        Some(p) => p.to_string_lossy().as_ref() == text,
        None => text.is_empty(),
    }
}

/// 按实际渲染行高滚动若干行；lines>0 向下，lines<0 向上。
fn scroll_by_lines(heights: &[i32], cur: i32, lines: i32) -> i32 {
    if heights.is_empty() {
        return 0;
    }
    // 当前滚动位置落在哪一行。
    let mut acc = 0i32;
    let mut idx = 0usize;
    for (i, h) in heights.iter().enumerate() {
        if acc >= cur {
            idx = i;
            break;
        }
        acc += *h;
        idx = i + 1;
    }
    let mut y = cur;
    if lines > 0 {
        for h in heights.iter().skip(idx).take(lines as usize) {
            y += *h;
        }
    } else {
        for h in heights.iter().take(idx).rev().take((-lines) as usize) {
            y -= *h;
        }
    }
    y.max(0)
}

/// 左列一行：默认配置条目（只读）+ 标记。
#[derive(Clone, PartialEq)]
struct LeftRow {
    id: usize,
    path: String,
    kind: Kind,
    key: String,
    value: String,
    inline: String,
    comment: String,
    line_text: String,
    mark: Mark,
    is_key: bool,
    entry: Entry,
    /// 实际渲染高度（用于精确计算滚动位置）。
    h: i32,
}

/// 右列一行：用户配置条目（完整 TOML，键行可编辑）。
#[derive(Clone, PartialEq)]
struct RightRow {
    id: usize,
    path: String,
    kind: Kind,
    section: String,
    array_index: usize,
    key: String,
    value: Signal<String>,
    /// 载入 / 上次保存时的值，用于判断就地改值后标题栏是否要显示未保存标记。
    orig: String,
    inline: String,
    comment: String,
    line_text: String,
    /// 实际渲染高度（用于精确计算滚动位置）。
    h: i32,
}

/// 左侧树形结构的一行：默认配置的段或键。
#[derive(Clone, PartialEq)]
struct TreeRow {
    id: usize,
    /// 与左右列条目对应的键路径 / 段路径。
    path: String,
    section: String,
    label: String,
    kind: Kind,
    depth: usize,
    collapsed: bool,
    h: i32,
}

#[derive(Clone, Copy)]
struct UiSignals {
    exe_text: Signal<String>,
    default_text: Signal<String>,
    user_text: Signal<String>,
    left_search: Signal<String>,
    right_search: Signal<String>,
    tree_rows: Signal<Vec<TreeRow>>,
    left_rows: Signal<Vec<LeftRow>>,
    right_rows: Signal<Vec<RightRow>>,
    tree_sel: Signal<usize>,
    left_sel: Signal<usize>,
    right_sel: Signal<usize>,
    tree_scroll: Signal<i32>,
    /// 树形栏固定段头：随滚动更新，不随列表滚出视野。
    tree_header: Signal<String>,
    left_scroll: Signal<i32>,
    right_scroll: Signal<i32>,
    left_nav: Signal<String>,
    right_nav: Signal<String>,
    status: Signal<String>,
    /// 加载统计，显示在自绘标题栏上。
    load_info: Signal<String>,
    title: Signal<String>,
    theme_dark: Signal<bool>,
    split_tree: Signal<f32>,
    split_left: Signal<f32>,
}

struct State {
    config: AppConfig,
    exe_path: Option<PathBuf>,
    default_path: Option<PathBuf>,
    user_path: Option<PathBuf>,
    default_entries: Vec<Entry>,
    user_entries: Vec<Entry>,
    next_id: usize,
    dirty: bool,
    message: String,
    load_info: String,
    tree_all: Vec<TreeRow>,
    left_all: Vec<LeftRow>,
    right_all: Vec<RightRow>,
    /// 折叠起来的段名集合。
    tree_collapsed: HashSet<String>,
    left_matches: Vec<usize>,
    right_matches: Vec<usize>,
    left_match_pos: usize,
    right_match_pos: usize,
    tree_ver: u64,
    left_ver: u64,
    right_ver: u64,
    left_search_ver: u64,
    right_search_ver: u64,
    /// 右列当前处于就地编辑状态的行 id（usize::MAX = 无）。
    editing_id: usize,
    /// 进入编辑时的原值：Esc 时把输入框已写入 signal 的内容还原回去。
    edit_backup: Option<(usize, String)>,
    /// 上次加载失败。避免每 80ms 重试读一个不存在的默认配置。
    load_failed: bool,
    /// 键盘翻页/上下作用的目标列。
    active_col: ActiveCol,
    /// 重启输入法服务的异步结果接收端。
    restart_rx: Option<mpsc::Receiver<String>>,
}

/// 从命令行参数中找出程序路径（wind_input.exe）。
/// 遍历所有参数，跳过 `--` 开关及其附带值，取第一个真实存在的文件；
/// 这样路径出现在任意位置、或与截图/点击等调试开关混用时都能生效。
fn cli_exe_path() -> Option<PathBuf> {
    const VALUE_FLAGS: &[&str] = &["--screenshot", "--click", "--rclick", "--type", "--key"];
    let mut skip_next = false;
    for arg in env::args().skip(1) {
        if skip_next {
            skip_next = false;
            continue;
        }
        if arg.starts_with("--") {
            if VALUE_FLAGS.contains(&arg.as_str()) {
                skip_next = true;
            }
            continue;
        }
        let path = PathBuf::from(&arg);
        if path.is_file() {
            return Some(path);
        }
    }
    None
}

/// 无参数启动时的兜底：枚举进程，找到正在运行的 wind_input.exe 并取回它的完整路径。
/// 这样用户直接双击本工具时，不必再手动挑选输入法程序。
/// 进程名比较不区分大小写（兼容 WindInput.exe / windinput.exe 等写法）；
/// 打不开的进程（权限不足或已退出）静默跳过。
fn running_exe_path() -> Option<PathBuf> {
    use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
        TH32CS_SNAPPROCESS,
    };
    use windows_sys::Win32::System::Threading::{
        OpenProcess, QueryFullProcessImageNameW, PROCESS_QUERY_LIMITED_INFORMATION,
    };

    const TARGETS: [&str; 2] = ["wind_input.exe", "windinput.exe"];
    let mut hits: Vec<PathBuf> = Vec::new();

    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snap == INVALID_HANDLE_VALUE || snap.is_null() {
            return None;
        }
        let mut entry: PROCESSENTRY32W = std::mem::zeroed();
        entry.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
        let mut ok = Process32FirstW(snap, &mut entry) != 0;
        while ok {
            let len = entry
                .szExeFile
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(entry.szExeFile.len());
            let name = String::from_utf16_lossy(&entry.szExeFile[..len]);
            if TARGETS.iter().any(|t| name.eq_ignore_ascii_case(t)) {
                let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, entry.th32ProcessID);
                if !handle.is_null() {
                    let mut buf = vec![0u16; 32768];
                    let mut size = buf.len() as u32;
                    if QueryFullProcessImageNameW(handle, 0, buf.as_mut_ptr(), &mut size) != 0 {
                        let path = PathBuf::from(String::from_utf16_lossy(
                            &buf[..size as usize],
                        ));
                        if path.is_file() {
                            hits.push(path);
                        }
                    }
                    CloseHandle(handle);
                }
            }
            ok = Process32NextW(snap, &mut entry) != 0;
        }
        CloseHandle(snap);
    }

    hits.sort_by_cached_key(|p| p.to_string_lossy().to_ascii_lowercase());
    hits.dedup_by(|a, b| {
        a.to_string_lossy().to_ascii_lowercase() == b.to_string_lossy().to_ascii_lowercase()
    });
    // 多个实例时优先选真正带配置目录的那个，否则取第一个。
    hits.iter()
        .find(|p| {
            p.parent()
                .map(|d| d.join("data").join("config.toml").is_file())
                .unwrap_or(false)
        })
        .or_else(|| hits.first())
        .cloned()
}

fn main() {
    // 隐藏自检：验证「加载 → 加入右列 → 保存 → 备份」完整链路。
    if env::args().any(|a| a == "--selftest") {
        run_selftest();
        return;
    }

    // 不写任何配置文件：每次启动都用内置默认值（深色主题）。
    let config = AppConfig::default();
    let state = Rc::new(RefCell::new(State {
        config,
        exe_path: None,
        default_path: None,
        user_path: None,
        default_entries: Vec::new(),
        user_entries: Vec::new(),
        next_id: 1,
        dirty: false,
        message: "就绪 — 请选择 wind_input.exe".to_string(),
        load_info: String::new(),
        tree_all: Vec::new(),
        left_all: Vec::new(),
        right_all: Vec::new(),
        tree_collapsed: HashSet::new(),
        left_matches: Vec::new(),
        right_matches: Vec::new(),
        left_match_pos: 0,
        right_match_pos: 0,
        tree_ver: 0,
        left_ver: 0,
        right_ver: 0,
        left_search_ver: 0,
        right_search_ver: 0,
        editing_id: usize::MAX,
        edit_backup: None,
        load_failed: false,
        active_col: ActiveCol::Right,
        restart_rx: None,
    }));

    let ui = UiSignals {
        exe_text: signal(String::new()),
        default_text: signal(String::new()),
        user_text: signal(String::new()),
        left_search: signal(String::new()),
        right_search: signal(String::new()),
        tree_rows: signal(Vec::<TreeRow>::new()),
        left_rows: signal(Vec::<LeftRow>::new()),
        right_rows: signal(Vec::<RightRow>::new()),
        tree_sel: signal(usize::MAX),
        left_sel: signal(usize::MAX),
        right_sel: signal(usize::MAX),
        tree_scroll: signal(0i32),
        tree_header: signal("当前段：—".to_string()),
        left_scroll: signal(0i32),
        right_scroll: signal(0i32),
        left_nav: signal("全部".to_string()),
        right_nav: signal("全部".to_string()),
        status: signal("就绪".to_string()),
        load_info: signal(String::new()),
        title: signal(APP_TITLE.to_string()),
        theme_dark: signal(state.borrow().config.dark),
        split_tree: signal(state.borrow().config.split_tree),
        split_left: signal(state.borrow().config.split_left),
    };

    // 初始路径：命令行参数 > 正在运行的 wind_input.exe > 内置默认。
    let from_cli = cli_exe_path();
    let from_proc = if from_cli.is_none() {
        running_exe_path()
    } else {
        None
    };
    let from_running = from_proc.is_some();
    {
        let exe_init = from_cli
            .or(from_proc)
            .map(|p| p.to_string_lossy().to_string())
            .or_else(|| {
                let s = state.borrow();
                if s.config.exe_path.is_empty() {
                    None
                } else {
                    Some(s.config.exe_path.clone())
                }
            });
        if let Some(exe) = exe_init {
            let (d, u) = derive_paths(Path::new(&exe));
            ui.exe_text.set(exe.clone());
            ui.default_text.set(d.to_string_lossy().to_string());
            ui.user_text.set(u.to_string_lossy().to_string());
            let mut s = state.borrow_mut();
            s.exe_path = Some(PathBuf::from(&exe));
            s.default_path = Some(d);
            s.user_path = Some(u);
        } else {
            let s = state.borrow();
            ui.exe_text.set(s.config.exe_path.clone());
            ui.default_text.set(s.config.default_path.clone());
            ui.user_text.set(s.config.user_path.clone());
        }
    }

    // 主题要在控件树构建前设好，固定色 span 才能按当前明暗解析。
    let initial_dark = state.borrow().config.dark;
    let initial_theme = if initial_dark {
        Theme::dark()
    } else {
        Theme::default()
    };
    windui::theme::set_current(Rc::new(initial_theme.clone()));

    // 构建 UI 前先加载文件，确保离屏截图也能看到内容。
    if state.borrow().default_path.is_some() {
        load_files(&state);
        sync_rows(&state, ui);
    }
    {
        let mut s = state.borrow_mut();
        // 路径来自运行中的进程时，状态栏明确说明来源（load_files 已把状态重置为「就绪」）。
        if from_running && !s.load_info.is_empty() {
            s.message = "已自动定位到运行中的 wind_input.exe".to_string();
        }
        ui.load_info.set(s.load_info.clone());
        ui.status.set(status_text(&s));
        ui.tree_header.set(tree_header_text(&s, ui.tree_scroll.get()));
    }

    let mut app = App::new(
        APP_TITLE,
        state.borrow().config.window_w,
        state.borrow().config.window_h,
    )
    .theme(initial_theme)
    .icon(IconSource::sized(app_icon_at))
    .frameless()
    .window_corner(WindowCorner::Round)
    .window_outline(WindowOutline::Theme)
    // Esc 不再关闭窗口；点 × 与 Alt+F4 仍走正常关闭决策。
    .escape_closes_window(false);
    let theme_handle = app.theme_handle();
    let content = build_ui(&state, ui, theme_handle);
    let poll_state = state.clone();
    app = app
        .title(ui.title)
        .content(content)
        .screenshot_from_args()
        .on_interval(Duration::from_millis(80), move |_| {
            poll_tick(&poll_state, ui);
        });

    // 键盘翻页/上下 + Esc 退出右列编辑。键先到焦点控件，输入框只放行
    // Esc / PageUp / PageDown；Up/Down 在输入框内仍归光标移动。
    let shortcut_state = state.clone();
    let shortcut_ui = ui;
    app = app.on_shortcut(move |_ctx, ev| {
        if !ev.pressed {
            return false;
        }
        match ev.key {
            Key::Escape => {
                let mut s = shortcut_state.borrow_mut();
                s.active_col = ActiveCol::Right;
                cancel_edit(&mut s)
            }
            Key::PageUp | Key::PageDown | Key::Up | Key::Down => {
                let s = shortcut_state.borrow();
                let col = s.active_col;
                let heights: Vec<i32> = match col {
                    ActiveCol::Tree => s.tree_all.iter().map(|r| r.h).collect(),
                    ActiveCol::Left => s.left_all.iter().map(|r| r.h).collect(),
                    ActiveCol::Right => s.right_all.iter().map(|r| r.h).collect(),
                };
                let cur = match col {
                    ActiveCol::Tree => shortcut_ui.tree_scroll.get(),
                    ActiveCol::Left => shortcut_ui.left_scroll.get(),
                    ActiveCol::Right => shortcut_ui.right_scroll.get(),
                };
                let lines = match ev.key {
                    Key::Up => -1,
                    Key::Down => 1,
                    Key::PageUp => -10,
                    Key::PageDown => 10,
                    _ => 0,
                };
                let next = scroll_by_lines(&heights, cur, lines);
                match col {
                    ActiveCol::Tree => {
                        shortcut_ui.tree_scroll.set(next);
                        shortcut_ui.tree_header.set(tree_header_text(&s, next));
                    }
                    ActiveCol::Left => shortcut_ui.left_scroll.set(next),
                    ActiveCol::Right => shortcut_ui.right_scroll.set(next),
                }
                true
            }
            _ => false,
        }
    });

    app = app.on_close_request(move |_| true);

    app.run();
}

/// 自绘标题栏：与内容同底色，只用一条强调色短线标记，避免反色横幅喧宾夺主。
/// 加载统计、主题切换与窗口按钮都在这一行。
fn title_bar(ui: UiSignals, theme: ThemeHandle, state: Shared) -> Element {
    Element::row()
        .height(32)
        .window_drag()
        .bg_role(Role::Bg)
        .padding_edges(Insets::new(14, 0, 4, 0))
        .spacing(9)
        .cross(Align::Center)
        .child(Element::row().width(3).height(18).bg_role(Role::Accent))
        .child(
            Element::label(APP_TITLE)
                .fg_role(Role::Text)
                .font_size(14.0)
                .font_weight(600),
        )
        .child(
            Element::label(APP_VERSION)
                .fg_role(Role::TextSubtle)
                .font_size(11.0),
        )
        .child(
            Element::label_signal(ui.load_info)
                .fg_role(Role::TextSubtle)
                .font_size(11.0)
                .width(280)
                .max_lines(1)
                .truncate(Truncate::End),
        )
        .child(Element::label("").weight(1.0))
        .child(theme_toggle(ui, theme, state))
        .child(Element::window_button(WindowButtonKind::Minimize).fg_role(Role::Text))
        .child(Element::window_button(WindowButtonKind::Maximize).fg_role(Role::Text))
        .child(Element::window_button(WindowButtonKind::Close).fg_role(Role::Text))
}

fn build_ui(state: &Shared, ui: UiSignals, theme: ThemeHandle) -> Element {
    let restart_ui = ui;
    let restart_state = state.clone();
    let restart_button = Element::button("重启输入法服务")
        .small()
        .on_click(move |_| restart_ime_service(&restart_state, restart_ui));
    let load_button = button_load(state.clone());
    let save_button = button_save(state.clone());
    let exe_row = path_row(
        PathKind::Exe,
        "wind_input.exe路径",
        ui.exe_text,
        state.clone(),
        ui,
        Some(restart_button),
    );

    let tree_ui = ui;
    let tree_state = state.clone();
    let tree_col = Element::col()
        .spacing(4)
        .child(Element::label("配置结构（默认配置）").font_weight(600))
        .child(
            Element::row()
                .height(24)
                .cross(Align::Center)
                .padding_edges(Insets::new(4, 0, 6, 0))
                .child(
                    Element::label_signal(ui.tree_header)
                        .fg(C_SECTION)
                        .font_size(11.0)
                        .font_weight(700)
                        .max_lines(1)
                        .truncate(Truncate::End)
                        .weight(1.0),
                ),
        )
        .child(
            Element::list_signal(
                ui.tree_rows,
                |r: &TreeRow| r.id,
                move |r: TreeRow| tree_row_element(r, tree_ui, tree_state.clone()),
            )
            .scroll_position(ui.tree_scroll)
            .padding_edges(Insets::new(0, 0, 12, 0))
            .width_match()
            .weight(1.0),
        );

    let left_ui = ui;
    let left_state = state.clone();
    let left_col = Element::col()
        .spacing(4)
        .child(Element::label("默认配置（只读）— 点条目后点「修改」加入右列").font_weight(600))
        .child(path_row(PathKind::Default, "", ui.default_text, state.clone(), ui, Some(load_button)))
        .child(search_bar(
            ui.left_search,
            ui.left_nav,
            Side::Left,
            state.clone(),
            ui,
        ))
        .child(
            Element::list_signal(
                ui.left_rows,
                |r: &LeftRow| r.id,
                move |r: LeftRow| left_row_element(r, left_ui, left_state.clone()),
            )
            .scroll_position(ui.left_scroll)
            .padding_edges(Insets::new(0, 0, 18, 0))
            .width_match()
            .weight(1.0),
        );

    let right_ui = ui;
    let right_state = state.clone();
    let right_col = Element::col()
        .spacing(4)
        .child(Element::label("用户配置（可编辑）— 修改值后点本行「保存」").font_weight(600))
        .child(path_row(PathKind::User, "", ui.user_text, state.clone(), ui, Some(save_button)))
        .child(search_bar(
            ui.right_search,
            ui.right_nav,
            Side::Right,
            state.clone(),
            ui,
        ))
        .child(
            Element::list_signal(
                ui.right_rows,
                |r: &RightRow| r.id,
                move |r: RightRow| right_row_element(r, right_ui, right_state.clone()),
            )
            .scroll_position(ui.right_scroll)
            .padding_edges(Insets::new(0, 0, 18, 0))
            .width_match()
            .weight(1.0),
        );

    Element::col()
        .fill()
        .padding(10)
        .spacing(8)
        .child(title_bar(ui, theme, state.clone()))
        .child(Element::label_signal(ui.status))
        .child(exe_row)
        .child(
            Element::split(
                Axis::Horizontal,
                tree_col,
                Element::split(Axis::Horizontal, left_col, right_col, ui.split_left),
                ui.split_tree,
            )
            .width_match()
            .weight(1.0),
        )
}

fn path_row(
    kind: PathKind,
    label: &str,
    text: Signal<String>,
    state: Shared,
    ui: UiSignals,
    trailing: Option<Element>,
) -> Element {
    let is_program = kind == PathKind::Exe;
    let label_w = if is_program { 160 } else { 56 };
    let mut row = Element::row().spacing(6);
    if !label.is_empty() {
        row = row.child(Element::label(format!("{:>4}", label)).width(label_w));
    }
    row = row
        .child(Element::text_input(text, "").height(24).weight(1.0))
        .child(
            Element::button("…").small().on_click(move |ctx| {
                let st = state.clone();
                let u = ui;
                // 只有程序路径行会连带派生另外两条；配置路径行只改自己那一行。
                let dlg = match kind {
                    PathKind::Exe => PickDialog::new()
                        .title("选择程序")
                        .file_name("wind_input.exe"),
                    PathKind::Default => PickDialog::new()
                        .title("选择默认配置")
                        .file_name("config.toml"),
                    PathKind::User => PickDialog::new()
                        .title("选择用户配置")
                        .file_name("config.toml"),
                };
                ctx.request_pick_file(dlg, move |picked| {
                    if let Some(path) = picked {
                        if kind == PathKind::Exe {
                            set_path(&st, &path, u);
                        } else {
                            set_single_path(&st, &path, u, kind);
                        }
                    }
                });
            }),
        );
    if let Some(extra) = trailing {
        row = row.child(extra);
    }
    row
}

/// 丢弃已加载数据与编辑状态：路径变化、重新加载、加载失败前的统一清理。
fn reset_loaded(s: &mut State) {
    s.tree_all.clear();
    s.left_all.clear();
    s.right_all.clear();
    s.default_entries.clear();
    s.user_entries.clear();
    s.load_info.clear();
    s.editing_id = usize::MAX;
    s.edit_backup = None;
    s.dirty = false;
    s.load_failed = false;
    s.left_matches.clear();
    s.right_matches.clear();
    s.left_match_pos = 0;
    s.right_match_pos = 0;
    // 置 1 让 sync_rows 把三列清空，避免路径已换、旧行还挂在界面上。
    s.tree_ver = 1;
    s.left_ver = 1;
    s.right_ver = 1;
}

fn set_path(state: &Shared, path: &Path, ui: UiSignals) {
    let (d, u) = derive_paths(path);
    ui.exe_text.set(path.to_string_lossy().to_string());
    ui.default_text.set(d.to_string_lossy().to_string());
    ui.user_text.set(u.to_string_lossy().to_string());
    let mut s = state.borrow_mut();
    s.exe_path = Some(path.to_path_buf());
    s.default_path = Some(d);
    s.user_path = Some(u);
    reset_loaded(&mut s);
}

/// 只设置某一条配置路径（默认 / 用户），不派生、不覆盖其它行。
fn set_single_path(state: &Shared, path: &Path, ui: UiSignals, kind: PathKind) {
    let text = path.to_string_lossy().to_string();
    let mut s = state.borrow_mut();
    match kind {
        PathKind::Default => {
            ui.default_text.set(text);
            s.default_path = Some(path.to_path_buf());
        }
        PathKind::User => {
            ui.user_text.set(text);
            s.user_path = Some(path.to_path_buf());
        }
        PathKind::Exe => unreachable!(),
    }
    reset_loaded(&mut s);
}

/// 进入某行的就地编辑：记住原值，Esc 时才能把输入框已写进 signal 的内容还原。
fn begin_edit(s: &mut State, id: usize, is_key: bool) {
    s.active_col = ActiveCol::Right;
    if !is_key {
        s.editing_id = usize::MAX;
        s.edit_backup = None;
        return;
    }
    if s.editing_id != id {
        s.edit_backup = s
            .right_all
            .iter()
            .find(|r| r.id == id)
            .map(|r| (id, r.value.get()));
        s.editing_id = id;
    }
}

/// Esc：退出编辑并还原本次输入；返回是否确实处理了 Esc。
fn cancel_edit(s: &mut State) -> bool {
    if s.editing_id == usize::MAX {
        return false;
    }
    if let Some((id, orig)) = s.edit_backup.take() {
        if let Some(r) = s.right_all.iter().find(|r| r.id == id) {
            r.value.set(orig);
        }
    }
    s.editing_id = usize::MAX;
    s.right_ver = 1;
    s.message = "已退出编辑，本次输入已还原".to_string();
    true
}

fn search_bar(
    text: Signal<String>,
    nav: Signal<String>,
    side: Side,
    state: Shared,
    ui: UiSignals,
) -> Element {
    let s_prev = state.clone();
    let s_next = state.clone();
    let s_focus = state;
    Element::row()
        .spacing(4)
        .child(
            Element::text_input(
                text,
                match side {
                    Side::Left => "搜索默认配置（键名/值/注释）",
                    Side::Right => "搜索用户配置（键名/值/注释）",
                },
            )
            .height(26)
            .weight(1.0)
            // 焦点落在搜索框时，PageUp/Down 也作用于本列。
            .on_nav_key(move |_ctx, ev| {
                if ev.pressed {
                    s_focus.borrow_mut().active_col = match side {
                        Side::Left => ActiveCol::Left,
                        Side::Right => ActiveCol::Right,
                    };
                }
                false
            }),
        )
        .child(
            Element::button("上一项")
                .small()
                .on_click(move |_| jump_match(&s_prev, side, -1, ui)),
        )
        .child(
            Element::button("下一项")
                .small()
                .on_click(move |_| jump_match(&s_next, side, 1, ui)),
        )
        .child(Element::label_signal(nav).width(58))
}

/// 搜索按钮：不筛选列表，仅在全部条目中定位到上一个/下一个匹配项。
fn jump_match(state: &Shared, side: Side, delta: i32, ui: UiSignals) {
    let name = match side {
        Side::Left => "默认配置",
        Side::Right => "用户配置",
    };
    let (id, pos, len, y) = {
        let s = state.borrow();
        let matches = match side {
            Side::Left => &s.left_matches,
            Side::Right => &s.right_matches,
        };
        if matches.is_empty() {
            (0usize, 0usize, 0usize, 0i32)
        } else {
            let n = matches.len() as i32;
            let cur = match side {
                Side::Left => s.left_match_pos,
                Side::Right => s.right_match_pos,
            };
            let p = (cur as i32 + delta).rem_euclid(n) as usize;
            let i = matches[p];
            // 增删行后 80ms 内 matches 可能还是旧索引，越界时宁可不跳也不能 panic。
            let hit = match side {
                Side::Left => s
                    .left_all
                    .get(i)
                    .map(|r| (r.id, scroll_left_to(&s.left_all, i))),
                Side::Right => s
                    .right_all
                    .get(i)
                    .map(|r| (r.id, scroll_right_to(&s.right_all, i))),
            };
            match hit {
                Some((row_id, y)) => (row_id, p, matches.len(), y),
                None => (0usize, 0usize, 0usize, 0i32),
            }
        }
    };
    if len == 0 {
        state.borrow_mut().message = format!("{}中没有匹配项", name);
        return;
    }
    {
        let mut s = state.borrow_mut();
        match side {
            Side::Left => s.left_match_pos = pos,
            Side::Right => s.right_match_pos = pos,
        }
        s.message = format!("{}已定位 {}/{}", name, pos + 1, len);
    }
    match side {
        Side::Left => {
            ui.left_sel.set(id);
            ui.left_scroll.set(y);
            ui.left_nav.set(format!("{}/{}", pos + 1, len));
        }
        Side::Right => {
            ui.right_sel.set(id);
            ui.right_scroll.set(y);
            ui.right_nav.set(format!("{}/{}", pos + 1, len));
        }
    }
}

/// 右列点击 → 左列定位到相同键路径（非键行按附近最近的键定位）。
fn locate_left_from_right(state: &Shared, right_id: usize, path: &str, ui: UiSignals) {
    let hit = {
        let s = state.borrow();
        let p = if s.left_all.iter().any(|r| r.path == path) {
            path.to_string()
        } else {
            nearby_key_path_right(&s.right_all, right_id).unwrap_or_default()
        };
        if p.is_empty() {
            None
        } else {
            s.left_all
                .iter()
                .position(|r| r.path == p)
                .map(|i| (p, s.left_all[i].id, scroll_left_to(&s.left_all, i)))
        }
    };
    if let Some((p, id, y)) = hit {
        ui.left_sel.set(id);
        ui.left_scroll.set(y);
        state.borrow_mut().message = format!("左列已定位：{}", p);
        locate_tree_from_path(state, &p, ui);
    }
}

/// 左列点击 → 右列定位到相同键路径（非键行按附近最近的键定位）。
fn locate_right_from_left(state: &Shared, left_id: usize, path: &str, ui: UiSignals) {
    let hit = {
        let s = state.borrow();
        let p = if s.right_all.iter().any(|r| r.path == path) {
            path.to_string()
        } else {
            nearby_key_path_left(&s.left_all, left_id).unwrap_or_default()
        };
        if p.is_empty() {
            None
        } else {
            s.right_all
                .iter()
                .position(|r| r.path == p)
                .map(|i| (p, s.right_all[i].id, scroll_right_to(&s.right_all, i)))
        }
    };
    if let Some((p, id, y)) = hit {
        ui.right_sel.set(id);
        ui.right_scroll.set(y);
        state.borrow_mut().message = format!("右列已定位：{}", p);
        locate_tree_from_path(state, &p, ui);
    }
}

/// 点分层段名的显示末段，例如 schema.codetable.english_merge → english_merge。
fn short_section(section: &str) -> &str {
    section.rsplit('.').next().unwrap_or(section)
}

/// 点分层段名的缩进层级：general = 0，schema.codetable.x = 2。
fn section_depth(section: &str) -> usize {
    if section.is_empty() {
        0
    } else {
        section.split('.').count() - 1
    }
}

/// 根据当前滚动位置求固定段头：取列表顶端那行所属的段（折叠的键不计入可见行）。
/// 固定段头按层级显示：`schema.codetable.frequency` → `schema>codetable>frequency`。
fn header_section_name(section: &str) -> String {
    if section.is_empty() {
        "(根)".to_string()
    } else {
        section.replace('.', ">")
    }
}

fn tree_header_text(state: &State, scroll: i32) -> String {
    let visible: Vec<&TreeRow> = state
        .tree_all
        .iter()
        .filter(|r| r.kind != Kind::Key || !state.tree_collapsed.contains(&r.section))
        .collect();
    if visible.is_empty() {
        return "当前段：—".to_string();
    }
    let idx = ((scroll / ROW_H).max(0) as usize).min(visible.len() - 1);
    let section = visible[..=idx]
        .iter()
        .rev()
        .find(|r| r.kind != Kind::Key);
    match section {
        Some(r) => format!("当前段：{}", header_section_name(&r.section)),
        None => "当前段：(根)".to_string(),
    }
}

/// 从默认条目构建树形结构：段按点分层缩进，键再缩进一级。
fn build_tree(entries: &[Entry], next_id: &mut usize, collapsed: &HashSet<String>) -> Vec<TreeRow> {
    let mut out = Vec::new();
    let mut root_added = false;
    for e in entries
        .iter()
        .filter(|e| matches!(e.kind, Kind::Key | Kind::Section | Kind::ArraySection))
    {
        match e.kind {
            Kind::Section | Kind::ArraySection => {
                let id = *next_id;
                *next_id += 1;
                out.push(TreeRow {
                    id,
                    path: e.path.clone(),
                    section: e.section.clone(),
                    label: if e.kind == Kind::ArraySection {
                        format!("[[{}]]", short_section(&e.section))
                    } else {
                        format!("[{}]", short_section(&e.section))
                    },
                    kind: e.kind,
                    depth: section_depth(&e.section),
                    collapsed: collapsed.contains(&e.section),
                    h: ROW_H,
                });
            }
            Kind::Key => {
                if e.section.is_empty() && !root_added {
                    root_added = true;
                    let id = *next_id;
                    *next_id += 1;
                    out.push(TreeRow {
                        id,
                        path: "(根)".to_string(),
                        section: String::new(),
                        label: "(根)".to_string(),
                        kind: Kind::Section,
                        depth: 0,
                        collapsed: collapsed.contains(""),
                        h: ROW_H,
                    });
                }
                let id = *next_id;
                *next_id += 1;
                out.push(TreeRow {
                    id,
                    path: e.path.clone(),
                    section: e.section.clone(),
                    label: e.key.clone(),
                    kind: Kind::Key,
                    depth: section_depth(&e.section) + 1,
                    collapsed: false,
                    h: ROW_H,
                });
            }
            _ => {}
        }
    }
    out
}

fn tree_row_element(row: TreeRow, ui: UiSignals, state: Shared) -> Element {
    let id = row.id;
    let path = row.path.clone();
    let section = row.section.clone();
    let is_section = row.kind != Kind::Key;
    let arrow = if is_section {
        if row.collapsed {
            "▸ "
        } else {
            "▾ "
        }
    } else {
        ""
    };
    let label = format!("{}{}", arrow, row.label);
    let st_vis = state.clone();
    let st_click = state.clone();
    let mut el = Element::row()
        .spacing(2)
        .cross(Align::Center)
        .height(row.h)
        .padding_edges(Insets::new(4 + row.depth as i32 * 12, 0, 6, 0))
        .child(
            Element::label(label)
                .fg(if is_section { C_SECTION } else { C_KEY })
                .font_size(FS)
                .font_weight(if is_section { 700 } else { 500 })
                .weight(1.0),
        );
    if !is_section {
        let section_vis = section.clone();
        el = el.visible_when(move || !st_vis.borrow().tree_collapsed.contains(&section_vis));
    }
    el.clickable()
        .on_click(move |_| {
            st_click.borrow_mut().active_col = ActiveCol::Tree;
            if is_section {
                let mut s = st_click.borrow_mut();
                if !s.tree_collapsed.insert(section.clone()) {
                    s.tree_collapsed.remove(&section);
                }
                let collapsed = s.tree_collapsed.contains(&section);
                for r in s.tree_all.iter_mut() {
                    if r.kind != Kind::Key && r.section == section {
                        r.collapsed = collapsed;
                    }
                }
                // 立即刷新箭头和固定段头，不依赖轮询（截图模式不跑定时器）。
                let header = tree_header_text(&s, ui.tree_scroll.get());
                ui.tree_header.set(header);
                ui.tree_rows.set(s.tree_all.clone());
                s.tree_ver = 0;
            } else {
                ui.tree_sel.set(id);
            }
            locate_columns_from_tree(&st_click, &path, &section, ui);
        })
        .bg_when(move || {
            if ui.tree_sel.get() == id {
                sel_bg(ui)
            } else {
                Color::TRANSPARENT
            }
        })
}

/// 树形图点击 → 左右两列都定位（右列没有该键时退到它所属的段）。
fn locate_columns_from_tree(state: &Shared, path: &str, section: &str, ui: UiSignals) {
    let left_hit = {
        let s = state.borrow();
        s.left_all
            .iter()
            .position(|r| r.path == path)
            .map(|i| (s.left_all[i].id, scroll_left_to(&s.left_all, i)))
    };
    if let Some((id, y)) = left_hit {
        ui.left_sel.set(id);
        ui.left_scroll.set(y);
    }
    let right_hit = {
        let s = state.borrow();
        s.right_all
            .iter()
            .position(|r| r.kind == Kind::Key && r.path == path)
            .or_else(|| {
                s.right_all.iter().rposition(|r| {
                    matches!(r.kind, Kind::Section | Kind::ArraySection) && r.section == section
                })
            })
            .map(|i| (s.right_all[i].id, scroll_right_to(&s.right_all, i)))
    };
    if let Some((id, y)) = right_hit {
        ui.right_sel.set(id);
        ui.right_scroll.set(y);
    }
    state.borrow_mut().message = format!("树形图已定位：{}", path);
}

/// 左右列点击时，让树形图同步选中对应节点。
/// 目标若在被折叠的段里，先自动展开；滚动偏移只按当前可见行累加。
fn locate_tree_from_path(state: &Shared, path: &str, ui: UiSignals) {
    let section = {
        let s = state.borrow();
        s.tree_all.iter().find(|r| r.path == path).map(|r| r.section.clone())
    };
    let Some(section) = section else {
        return;
    };
    if state.borrow().tree_collapsed.contains(&section) {
        let mut s = state.borrow_mut();
        s.tree_collapsed.remove(&section);
        for r in s.tree_all.iter_mut() {
            if r.kind != Kind::Key && r.section == section {
                r.collapsed = false;
            }
        }
        ui.tree_rows.set(s.tree_all.clone());
        s.tree_ver = 0;
    }
    let s = state.borrow();
    let visible: Vec<&TreeRow> = s
        .tree_all
        .iter()
        .filter(|r| r.kind != Kind::Key || !s.tree_collapsed.contains(&r.section))
        .collect();
    if let Some(pos) = visible.iter().position(|r| r.path == path) {
        let y: i32 = visible.iter().take(pos).map(|r| r.h).sum();
        ui.tree_sel.set(visible[pos].id);
        ui.tree_scroll.set((y - 60).max(0));
        let header = tree_header_text(&s, ui.tree_scroll.get());
        ui.tree_header.set(header);
    }
}

fn left_row_element(row: LeftRow, ui: UiSignals, state: Shared) -> Element {
    let id = row.id;
    let is_key = row.is_key;
    let mut children: Vec<Element> = Vec::new();
    if is_key {
        if row.mark.overridden {
            children.push(
                Element::label("[覆]")
                    .fg(C_OVER)
                    .font_size(FS)
                    .font_weight(700),
            );
        }
        if row.mark.changed {
            children.push(
                Element::label("[改]")
                    .fg(C_CHANGED)
                    .font_size(FS)
                    .font_weight(700),
            );
        }
        children.push(
            Element::label(row.key.clone())
                .fg(C_KEY)
                .font_size(FS)
                .font_weight(600),
        );
        children.push(Element::label(" = ").fg(C_PUNCT).font_size(FS));
        children.push(Element::label(row.value.clone()).fg(C_VAL).font_size(FS));
        if !row.inline.is_empty() {
            children.push(
                Element::label(row.inline.clone())
                    .fg(C_COMMENT)
                    .italic()
                    .font_size(FS),
            );
        }
    } else if row.kind == Kind::Comment {
        children.push(
            Element::label(row.comment.clone())
                .fg(C_COMMENT)
                .italic()
                .font_size(FS)
                .line_height(1.5)
                .width_match(),
        );
    } else if row.kind == Kind::Blank {
        children.push(Element::label(" ").font_size(FS));
    } else {
        children.push(
            Element::label(row.line_text.clone())
                .fg(C_SECTION)
                .font_size(FS)
                .font_weight(700),
        );
    }

    let row_h = row.h;
    let p = row.path.clone();
    let st = state;
    let mut el = Element::row()
        .spacing(6)
        .cross(Align::Center)
        .children(children);
    if is_key {
        let st_btn = st.clone();
        let entry = row.entry.clone();
        el = el.child(
            Element::button("修改")
                .small()
                .on_click(move |_| add_to_right(&st_btn, &entry))
                .visible_when(move || ui.left_sel.get() == id),
        );
    }
    let el = el.width_match().height(row_h);
    el.clickable()
        .on_click(move |_| {
            st.borrow_mut().active_col = ActiveCol::Left;
            ui.left_sel.set(id);
            locate_right_from_left(&st, id, &p, ui);
        })
        .bg_when(move || {
            if ui.left_sel.get() == id {
                sel_bg(ui)
            } else {
                Color::TRANSPARENT
            }
        })
}

fn right_row_element(row: RightRow, ui: UiSignals, state: Shared) -> Element {
    let id = row.id;
    let path = row.path.clone();
    // 默认把值画成普通文字：这样整行（包括值区域）右键都能弹出「删除」菜单。
    // 左键点该行才切换成输入框就地编辑，windui 的输入框自带右键剪切/复制菜单。
    let focus_trig = signal(0u64);
    let mut children: Vec<Element> = Vec::new();
    match row.kind {
        Kind::Key => {
            children.push(
                Element::label(row.key.clone())
                    .fg(C_KEY)
                    .font_size(FS)
                    .font_weight(600),
            );
            children.push(Element::label(" = ").fg(C_PUNCT).font_size(FS));
            let st_input = state.clone();
            let p_input = path.clone();
            let edit_state = state.clone();
            let esc_state = state.clone();
            let label_state = state.clone();
            children.push(
                Element::label_signal(row.value)
                    .fg(C_VAL)
                    .font_size(FS)
                    .weight(1.0)
                    .visible_when(move || label_state.borrow().editing_id != id),
            );
            children.push(
                Element::text_input(row.value, "")
                    .height(24)
                    .weight(1.0)
                    .font_size(FS)
                    .fg(C_VAL)
                    // 光标放在开头，保证折叠后的 [] / {} / 三引号从首字符可见。
                    .select_range(0, 0)
                    .focus_when(focus_trig)
                    .visible_when(move || edit_state.borrow().editing_id == id)
                    // 编辑框内按 Esc：退出本行编辑并还原成普通文字。
                    .on_nav_key(move |_ctx, ev| {
                        if !ev.pressed {
                            return false;
                        }
                        let mut s = esc_state.borrow_mut();
                        s.active_col = ActiveCol::Right;
                        if ev.key == Key::Escape && s.editing_id == id {
                            cancel_edit(&mut s)
                        } else {
                            false
                        }
                    })
                    .on_click(move |_| {
                        ui.right_sel.set(id);
                        locate_left_from_right(&st_input, id, &p_input, ui);
                    }),
            );
            if !row.inline.is_empty() {
                children.push(
                    Element::label(row.inline.clone())
                        .fg(C_COMMENT)
                        .italic()
                        .font_size(FS),
                );
            }
        }
        Kind::Comment => {
            children.push(
                Element::label(row.comment.clone())
                    .fg(C_COMMENT)
                    .italic()
                    .font_size(FS)
                    .line_height(1.1)
                    .width_match(),
            );
        }
        Kind::Blank => {
            children.push(Element::label(" ").font_size(FS));
        }
        _ => {
            children.push(
                Element::label(row.line_text.clone())
                    .fg(C_SECTION)
                    .font_size(FS)
                    .font_weight(700),
            );
        }
    }

    let row_h = row.h;
    let is_key = row.kind == Kind::Key;
    let st_click = state.clone();
    let st_menu = state;
    let p = path;
    let trig_click = focus_trig;
    let mut el = Element::row()
        .spacing(6)
        .cross(Align::Center)
        .children(children)
        .width_match()
        .height(row_h);
    if is_key {
        el = el.on_context_menu(move || vec![delete_menu_item(&st_menu, id)]);
    }
    el.clickable()
        .on_click(move |_| {
            ui.right_sel.set(id);
            {
                let mut s = st_click.borrow_mut();
                begin_edit(&mut s, id, is_key);
            }
            trig_click.update(|n| *n += 1);
            locate_left_from_right(&st_click, id, &p, ui);
        })
        .bg_when(move || {
            if ui.right_sel.get() == id {
                sel_bg(ui)
            } else {
                Color::TRANSPARENT
            }
        })
}

fn delete_menu_item(state: &Shared, id: usize) -> MenuItem {
    let st = state.clone();
    MenuItem::run("删除", move |_ctx| delete_right_entry(&st, id), false).danger()
}

fn delete_right_entry(state: &Shared, id: usize) {
    let mut s = state.borrow_mut();
    s.right_all.retain(|r| r.id != id);
    if s.editing_id == id {
        s.editing_id = usize::MAX;
        s.edit_backup = None;
    }
    s.dirty = true;
    s.right_ver = 1;
    s.message = "已删除条目".to_string();
}

/// 把左列默认条目复制进右列（键路径已存在则不重复添加）。
fn add_to_right(state: &Shared, entry: &Entry) {
    if entry.kind != Kind::Key {
        return;
    }
    let mut s = state.borrow_mut();
    if s
        .right_all
        .iter()
        .any(|r| r.kind == Kind::Key && r.path == entry.path)
    {
        s.message = format!("右列已存在 {}", entry.path);
        s.right_ver = 1;
        return;
    }

    let new_id = |s: &mut State| {
        let id = s.next_id;
        s.next_id += 1;
        id
    };

    let mut at;
    let sec = s.right_all.iter().position(|r| {
        matches!(r.kind, Kind::Section | Kind::ArraySection)
            && r.section == entry.section
            && r.array_index == entry.array_index
    });
    if let Some(p) = sec {
        at = p + 1;
        while at < s.right_all.len()
            && !matches!(s.right_all[at].kind, Kind::Section | Kind::ArraySection)
        {
            at += 1;
        }
    } else {
        let sid = new_id(&mut s);
        let line_text = if entry.array_index > 0 {
            format!("[[{}]]", entry.section)
        } else {
            format!("[{}]", entry.section)
        };
        s.right_all.push(RightRow {
            id: sid,
            path: format!("[{}]", entry.section),
            kind: if entry.array_index > 0 {
                Kind::ArraySection
            } else {
                Kind::Section
            },
            section: entry.section.clone(),
            array_index: entry.array_index,
            key: String::new(),
            value: signal(String::new()),
            orig: String::new(),
            inline: String::new(),
            comment: String::new(),
            line_text,
            h: ROW_H,
        });
        // 新段头已追加到末尾，键必须插在它后面（否则界面上键会出现在段头之前）。
        at = s.right_all.len();
    }

    // 只复制键本身：默认配置里的说明注释属于只读参照，不写进用户配置。
    let kid = new_id(&mut s);
    s.right_all.insert(
        at,
        RightRow {
            id: kid,
            path: entry.path.clone(),
            kind: Kind::Key,
            section: entry.section.clone(),
            array_index: entry.array_index,
            key: entry.key.clone(),
            value: signal(entry.value.clone()),
            orig: entry.value.clone(),
            inline: entry.inline.clone(),
            comment: String::new(),
            line_text: format!("{} = {}", entry.key, entry.value),
            h: ROW_H,
        },
    );
    s.dirty = true;
    s.right_ver = 1;
    s.message = format!("已加入右列：{}", entry.path);
}

// ---------- 轮询同步 ----------

fn poll_tick(state: &Shared, ui: UiSignals) {
    {
        let mut s = state.borrow_mut();
        let mut config_changed = false;
        let exe = ui.exe_text.get();
        if !path_matches(&s.exe_path, &exe) {
            s.exe_path = if exe.is_empty() {
                None
            } else {
                Some(PathBuf::from(&exe))
            };
            // 手动输入了程序路径：指向真实文件时，与「…」选择一样自动派生两份配置。
            if let Some(p) = s.exe_path.clone().filter(|p| p.is_file()) {
                let (d, u) = derive_paths(&p);
                let ds = d.to_string_lossy().to_string();
                let us = u.to_string_lossy().to_string();
                if ui.default_text.get() != ds || ui.user_text.get() != us {
                    ui.default_text.set(ds);
                    ui.user_text.set(us);
                    s.default_path = Some(d);
                    s.user_path = Some(u);
                    config_changed = true;
                }
            }
        }
        let d = ui.default_text.get();
        if !path_matches(&s.default_path, &d) {
            s.default_path = if d.is_empty() {
                None
            } else {
                Some(PathBuf::from(&d))
            };
            config_changed = true;
        }
        let u = ui.user_text.get();
        if !path_matches(&s.user_path, &u) {
            s.user_path = if u.is_empty() {
                None
            } else {
                Some(PathBuf::from(&u))
            };
            config_changed = true;
        }
        // 只有配置来源真的变了才丢弃已加载数据；单独改程序路径不触发重新读盘。
        if config_changed {
            reset_loaded(&mut s);
        }
    }

    let need_load = {
        let s = state.borrow();
        s.left_all.is_empty()
            && s.default_entries.is_empty()
            && s.default_path.is_some()
            && !s.load_failed
    };
    if need_load {
        load_files(state);
        ui.default_text
            .set(state.borrow().default_path.as_ref().map(|p| p.to_string_lossy().to_string()).unwrap_or_default());
        ui.user_text
            .set(state.borrow().user_path.as_ref().map(|p| p.to_string_lossy().to_string()).unwrap_or_default());
        ui.exe_text
            .set(state.borrow().exe_path.as_ref().map(|p| p.to_string_lossy().to_string()).unwrap_or_default());
    }

    sync_rows(state, ui);

    // 重启服务是异步的：结果通过 channel 回到 UI 线程后再写入状态栏。
    {
        let mut s = state.borrow_mut();
        if let Some(msg) = s.restart_rx.as_ref().and_then(|rx| rx.try_recv().ok()) {
            s.message = msg;
            s.restart_rx = None;
        }
    }

    // 就地改值也要显示未保存标记：与载入/上次保存时的值逐一比较。
    {
        let mut s = state.borrow_mut();
        if !s.dirty
            && s.right_all
                .iter()
                .any(|r| r.kind == Kind::Key && r.value.get() != r.orig)
        {
            s.dirty = true;
        }
    }

    let header = {
        let s = state.borrow();
        tree_header_text(&s, ui.tree_scroll.get())
    };
    if ui.tree_header.get() != header {
        ui.tree_header.set(header);
    }

    let s = state.borrow();
    ui.status.set(status_text(&s));
    if ui.load_info.get() != s.load_info {
        ui.load_info.set(s.load_info.clone());
    }
    ui.title.set(title_text(&s));
}

/// 数据变化时重建列表行；搜索词变化或数据变化都重新计算匹配位置（不过滤）。
fn sync_rows(state: &Shared, ui: UiSignals) {
    let (tv, lv, rv, lsv, rsv) = {
        let s = state.borrow();
        (
            s.tree_ver,
            s.left_ver,
            s.right_ver,
            s.left_search_ver,
            s.right_search_ver,
        )
    };
    let lq = ui.left_search.get();
    let rq = ui.right_search.get();
    if tv != 0 {
        let rows = state.borrow().tree_all.clone();
        ui.tree_rows.set(rows);
        state.borrow_mut().tree_ver = 0;
    }
    let l_data = lv != 0;
    let r_data = rv != 0;
    let l_match = l_data || lsv != ui.left_search.version();
    let r_match = r_data || rsv != ui.right_search.version();

    if l_data {
        let rows = state.borrow().left_all.clone();
        ui.left_rows.set(rows);
        state.borrow_mut().left_ver = 0;
    }
    if l_match {
        {
            let mut s = state.borrow_mut();
            recompute_matches(&mut s, Side::Left, &lq);
            s.left_match_pos = 0;
            s.left_search_ver = ui.left_search.version();
        }
        let nav = {
            let s = state.borrow();
            nav_text(&lq, &s.left_matches, s.left_match_pos)
        };
        ui.left_nav.set(nav);
    }

    if r_data {
        let rows = state.borrow().right_all.clone();
        ui.right_rows.set(rows);
        state.borrow_mut().right_ver = 0;
    }
    if r_match {
        {
            let mut s = state.borrow_mut();
            recompute_matches(&mut s, Side::Right, &rq);
            s.right_match_pos = 0;
            s.right_search_ver = ui.right_search.version();
        }
        let nav = {
            let s = state.borrow();
            nav_text(&rq, &s.right_matches, s.right_match_pos)
        };
        ui.right_nav.set(nav);
    }
}

fn recompute_matches(s: &mut State, side: Side, query: &str) {
    let matches: Vec<usize> = {
        let rows: Vec<(String, String)> = match side {
            Side::Left => s
                .left_all
                .iter()
                .map(|r| {
                    let main = if r.is_key {
                        format!("{} = {} {}", r.key, r.value, r.path)
                    } else {
                        format!("{} {}", r.line_text, r.comment)
                    };
                    (main, r.inline.clone())
                })
                .collect(),
            Side::Right => s
                .right_all
                .iter()
                .map(|r| {
                    let main = if r.kind == Kind::Key {
                        format!("{} = {} {} {}", r.key, r.value.get(), r.path, r.section)
                    } else {
                        format!("{} {} {}", r.line_text, r.comment, r.section)
                    };
                    (main, r.inline.clone())
                })
                .collect(),
        };
        rows.iter()
            .enumerate()
            .filter(|(_, (m, c))| row_matches(query, m, c))
            .map(|(i, _)| i)
            .collect()
    };
    match side {
        Side::Left => s.left_matches = matches,
        Side::Right => s.right_matches = matches,
    }
}

fn nav_text(query: &str, matches: &[usize], pos: usize) -> String {
    if query.trim().is_empty() {
        return "全部".to_string();
    }
    if matches.is_empty() {
        return "0/0".to_string();
    }
    format!("{}/{}", pos + 1, matches.len())
}

fn row_matches(query: &str, main: &str, comment: &str) -> bool {
    let q = query.trim();
    if q.is_empty() {
        return true;
    }
    let lower = q.to_ascii_lowercase();
    main.to_ascii_lowercase().contains(&lower)
        || comment.to_ascii_lowercase().contains(&lower)
}

fn status_text(s: &State) -> String {
    s.message.clone()
}

fn title_text(s: &State) -> String {
    let name = s
        .user_path
        .as_ref()
        .map(|p| p.file_name().unwrap_or_default().to_string_lossy().to_string())
        .unwrap_or_else(|| "未加载".to_string());
    let mark = if s.dirty { " *" } else { "" };
    format!("{} — {}{}", APP_TITLE, name, mark)
}

// ---------- 文件加载与保存 ----------

fn load_files(state: &Shared) {
    let (default_path, user_path) = {
        let s = state.borrow();
        (s.default_path.clone(), s.user_path.clone())
    };
    let default_path = match default_path {
        Some(p) => p,
        None => return,
    };

    let default_text = match fs::read_to_string(&default_path) {
        Ok(v) => v,
        Err(e) => {
            let mut s = state.borrow_mut();
            s.load_failed = true;
            s.load_info.clear();
            s.message = format!("读取默认配置失败：{}", e);
            return;
        }
    };
    let default_entries = parse(&default_text);
    let user_entries = match user_path.as_ref().and_then(|p| fs::read_to_string(p).ok()) {
        Some(v) => parse(&v),
        None => Vec::new(),
    };
    let marks = compute_marks(&default_entries, &user_entries);

    let mut s = state.borrow_mut();
    s.default_entries = default_entries.clone();
    s.user_entries = user_entries.clone();
    s.next_id = 1;
    let collapsed = s.tree_collapsed.clone();
    s.tree_all = build_tree(&default_entries, &mut s.next_id, &collapsed);
    s.left_all = default_entries.iter().map(|e| left_row_from(e, &marks)).collect();
    let mut next_id = s.next_id;
    s.right_all = user_entries
        .iter()
        .map(|e| right_row_from(e, &mut next_id))
        .collect();
    s.next_id = next_id;
    s.tree_ver = 1;
    s.left_ver = 1;
    s.right_ver = 1;
    s.editing_id = usize::MAX;
    s.edit_backup = None;
    s.dirty = false;
    s.load_failed = false;
    // 统计文字只在标题栏显示；状态栏留给操作反馈。
    s.load_info = format!(
        "已加载默认配置（{} 条），用户覆盖 {} 条",
        s.left_all.iter().filter(|r| r.is_key).count(),
        s.right_all.iter().filter(|r| r.kind == Kind::Key).count()
    );
    s.message = "就绪".to_string();
}

fn left_row_from(e: &Entry, marks: &std::collections::HashMap<String, Mark>) -> LeftRow {
    let is_key = e.kind == Kind::Key;
    let comment = e.leading.first().cloned().unwrap_or_default();
    LeftRow {
        id: e.id,
        path: e.path.clone(),
        kind: e.kind,
        key: e.key.clone(),
        value: e.value.clone(),
        inline: e.inline.clone(),
        comment: comment.clone(),
        line_text: e.display(),
        mark: marks.get(&e.path).copied().unwrap_or_default(),
        is_key,
        entry: e.clone(),
        h: row_height(e.kind, &comment, is_key, LINE_H_LEFT),
    }
}

fn right_row_from(e: &Entry, next_id: &mut usize) -> RightRow {
    let id = *next_id;
    *next_id += 1;
    let comment = e.leading.first().cloned().unwrap_or_default();
    RightRow {
        id,
        path: e.path.clone(),
        kind: e.kind,
        section: e.section.clone(),
        array_index: e.array_index,
        key: e.key.clone(),
        value: signal(e.value.clone()),
        orig: e.value.clone(),
        inline: e.inline.clone(),
        comment: comment.clone(),
        line_text: e.display(),
        h: row_height(e.kind, &comment, e.kind == Kind::Key, LINE_H_RIGHT),
    }
}

fn button_load(state: Shared) -> Element {
    Element::button("重新加载").small().on_click(move |_| {
        reset_loaded(&mut state.borrow_mut());
    })
}

fn button_save(state: Shared) -> Element {
    Element::button("保存").small().on_click(move |_| {
        save_user_and_backup(&state);
    })
}

/// 调用所选 wind_input.exe 的 restart 子命令（文档：不接受参数）。
/// 命令在后台线程执行，避免阻塞 UI；CREATE_NO_WINDOW 防止闪出控制台黑窗。
fn restart_ime_service(state: &Shared, ui: UiSignals) {
    let exe = {
        let typed = ui.exe_text.get();
        if !typed.trim().is_empty() {
            PathBuf::from(typed)
        } else {
            match state.borrow().exe_path.clone() {
                Some(p) => p,
                None => {
                    state.borrow_mut().message = "请先选择 wind_input.exe".to_string();
                    return;
                }
            }
        }
    };
    if !exe.is_file() {
        state.borrow_mut().message = format!("程序文件不存在：{}", exe.display());
        return;
    }

    let (tx, rx) = mpsc::channel();
    {
        let mut s = state.borrow_mut();
        s.restart_rx = Some(rx);
        s.message = "正在重启输入法服务…".to_string();
    }
    ui.status.set("正在重启输入法服务…".to_string());

    std::thread::spawn(move || {
        const CREATE_NO_WINDOW: u32 = 0x08000000;
        let output = Command::new(&exe)
            .arg("restart")
            .current_dir(exe.parent().unwrap_or(Path::new(".")))
            .creation_flags(CREATE_NO_WINDOW)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .output();
        let message = match output {
            Ok(out) if out.status.success() => {
                let last = String::from_utf8_lossy(&out.stdout)
                    .lines()
                    .map(str::trim)
                    .rfind(|l| !l.is_empty())
                    .unwrap_or("")
                    .to_string();
                if last.is_empty() {
                    "输入法服务已重启".to_string()
                } else if last.starts_with('✓') {
                    last
                } else {
                    format!("输入法服务已重启：{}", last)
                }
            }
            Ok(out) => {
                let first = String::from_utf8_lossy(&out.stderr)
                    .lines()
                    .map(str::trim)
                    .find(|l| !l.is_empty())
                    .unwrap_or("")
                    .to_string();
                if first.is_empty() {
                    format!("重启失败：退出码 {}", out.status)
                } else {
                    format!("重启失败：{}", first)
                }
            }
            Err(e) => format!("重启失败：{}", e),
        };
        let _ = tx.send(message);
    });
}

fn theme_toggle(ui: UiSignals, theme: ThemeHandle, state: Shared) -> Element {
    let light_ui = ui;
    let light_theme = theme.clone();
    let light_state = state.clone();
    let dark_ui = ui;
    let dark_theme = theme;
    let dark_state = state;
    Element::row()
        .spacing(2)
        .child(
            Element::button("浅色")
                .small()
                .on_click(move |_| {
                    light_ui.theme_dark.set(false);
                    light_state.borrow_mut().config.dark = false;
                    light_theme.set(Theme::default());
                })
                .visible_when(move || light_ui.theme_dark.get()),
        )
        .child(
            Element::button("深色")
                .small()
                .on_click(move |_| {
                    dark_ui.theme_dark.set(true);
                    dark_state.borrow_mut().config.dark = true;
                    dark_theme.set(Theme::dark());
                })
                .visible_when(move || !dark_ui.theme_dark.get()),
        )
}

fn save_user_and_backup(state: &Shared) {
    let (user_path, entries) = {
        let s = state.borrow();
        let path = match s.user_path.clone() {
            Some(p) => p,
            None => {
                drop(s);
                state.borrow_mut().message = "请先设置用户配置路径".to_string();
                return;
            }
        };
        let rows: Vec<Entry> = s
            .right_all
            .iter()
            .map(|r| Entry {
                id: r.id,
                kind: r.kind,
                section: r.section.clone(),
                array_index: r.array_index,
                key: r.key.clone(),
                value: if r.kind == Kind::Key {
                    r.value.get()
                } else {
                    String::new()
                },
                inline: r.inline.clone(),
                leading: if r.kind == Kind::Comment {
                    vec![r.comment.clone()]
                } else {
                    Vec::new()
                },
                path: r.path.clone(),
                line: 0,
            })
            .collect();
        (path, rows)
    };

    let text = serialize_user(&entries);
    if let Some(parent) = user_path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    if let Err(e) = fs::write(&user_path, &text) {
        state.borrow_mut().message = format!("保存用户配置失败：{}", e);
        return;
    }

    let backup_dir = env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.join("Backup")))
        .unwrap_or_else(|| PathBuf::from("Backup"));
    let _ = fs::create_dir_all(&backup_dir);
    let backup_path = backup_dir.join(backup_name_local());
    let backup_result = fs::write(&backup_path, &text);

    let default_entries = state.borrow().default_entries.clone();
    let marks = compute_marks(&default_entries, &entries);
    let mut s = state.borrow_mut();
    s.user_entries = entries;
    for row in s.left_all.iter_mut() {
        if let Some(m) = marks.get(&row.path) {
            row.mark = *m;
        }
    }
    s.left_ver = 1;
    // 保存后刷新「原值」基准，否则标题栏会一直显示未保存标记。
    for row in s.right_all.iter_mut() {
        row.orig = row.value.get();
    }
    s.dirty = false;
    s.message = match backup_result {
        Ok(_) => format!(
            "已保存并备份：{}",
            backup_path.file_name().unwrap_or_default().to_string_lossy()
        ),
        Err(e) => format!("已保存，但备份失败：{}", e),
    };
}

// ---------- 隐藏自检 ----------

fn selftest_ui() -> UiSignals {
    UiSignals {
        exe_text: signal(String::new()),
        default_text: signal(String::new()),
        user_text: signal(String::new()),
        left_search: signal(String::new()),
        right_search: signal(String::new()),
        tree_rows: signal(Vec::new()),
        left_rows: signal(Vec::new()),
        right_rows: signal(Vec::new()),
        tree_sel: signal(usize::MAX),
        left_sel: signal(usize::MAX),
        right_sel: signal(usize::MAX),
        tree_scroll: signal(0i32),
        tree_header: signal("当前段：—".to_string()),
        left_scroll: signal(0i32),
        right_scroll: signal(0i32),
        left_nav: signal("全部".to_string()),
        right_nav: signal("全部".to_string()),
        status: signal(String::new()),
        load_info: signal(String::new()),
        title: signal(String::new()),
        theme_dark: signal(false),
        split_tree: signal(0.20),
        split_left: signal(0.56),
    }
}

fn run_selftest() {
    let mut log = String::new();
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("sample/WindInput");
    let exe = root.join("wind_input.exe");
    let (d, u) = derive_paths(&exe);
    // 自检会实际保存一次用户配置，结束后恢复原文件，避免污染示例样本。
    let original_user_text = fs::read_to_string(&u).unwrap_or_default();
    let state = Rc::new(RefCell::new(State {
        config: AppConfig::default(),
        exe_path: Some(exe),
        default_path: Some(d),
        user_path: Some(u.clone()),
        default_entries: Vec::new(),
        user_entries: Vec::new(),
        next_id: 1,
        dirty: false,
        message: String::new(),
        load_info: String::new(),
        tree_all: Vec::new(),
        left_all: Vec::new(),
        right_all: Vec::new(),
        tree_collapsed: HashSet::new(),
        left_matches: Vec::new(),
        right_matches: Vec::new(),
        left_match_pos: 0,
        right_match_pos: 0,
        tree_ver: 0,
        left_ver: 0,
        right_ver: 0,
        left_search_ver: 0,
        right_search_ver: 0,
        editing_id: usize::MAX,
        edit_backup: None,
        load_failed: false,
        active_col: ActiveCol::Right,
        restart_rx: None,
    }));
    load_files(&state);
    {
        let mut s = state.borrow_mut();
        log.push_str(&format!(
            "SELFTEST loaded left={} right_all={} right_keys={}\n",
            s.left_all.len(),
            s.right_all.len(),
            s.right_all.iter().filter(|r| r.kind == Kind::Key).count()
        ));
        assert!(s.left_all.iter().any(|r| r.path == "general.language" && r.mark.changed));
        assert_eq!(s.right_all.iter().filter(|r| r.kind == Kind::Key).count(), 3);
        assert!(s.tree_all.iter().any(|r| r.kind == Kind::Section && r.section == "general"));
        assert!(s.tree_all.iter().any(|r| r.kind == Kind::Key && r.path == "general.language"));
        log.push_str(&format!("SELFTEST tree rows={}\n", s.tree_all.len()));
        recompute_matches(&mut s, Side::Left, "candidates");
        assert_eq!(s.left_matches.len(), 1);
        log.push_str(&format!(
            "SELFTEST search candidates matches={}\n",
            s.left_matches.len()
        ));
        let idx = s
            .left_all
            .iter()
            .position(|r| r.path == "general.language")
            .unwrap();
        let expect: i32 = s
            .left_all
            .iter()
            .take(idx)
            .map(|r| r.h)
            .sum::<i32>()
            .saturating_sub(60)
            .max(0);
        assert_eq!(scroll_left_to(&s.left_all, idx), expect);
    }
    // 双向定位：右列点击 → 左列选中；左列点击 → 右列选中。
    {
        let ui = selftest_ui();
        let (rid, path) = {
            let s = state.borrow();
            let r = s
                .right_all
                .iter()
                .find(|r| r.kind == Kind::Key && r.path == "general.language")
                .unwrap();
            (r.id, r.path.clone())
        };
        // 搜索「下一项」也要高亮命中行（注释等非键行同样可高亮）。
        jump_match(&state, Side::Left, 1, ui);
        assert!(ui.left_sel.get() != 0, "搜索跳转没有高亮命中行");
        log.push_str(&format!("SELFTEST search jump highlights left#{}\n", ui.left_sel.get()));

        locate_left_from_right(&state, rid, &path, ui);
        let lid = ui.left_sel.get();
        assert!(lid != 0, "右列点击没有定位到左列");
        locate_right_from_left(&state, lid, &path, ui);
        assert_eq!(ui.right_sel.get(), rid, "左列点击没有定位回右列");
        log.push_str(&format!(
            "SELFTEST locate right#{} -> left#{} -> right#{}, scroll={}\n",
            rid,
            lid,
            ui.right_sel.get(),
            ui.left_scroll.get()
        ));
        // 树形图点击 → 左右两列同时定位；左右列点击 → 树形图同步选中。
        let tree_id = state
            .borrow()
            .tree_all
            .iter()
            .find(|r| r.path == "general.language")
            .unwrap()
            .id;
        locate_columns_from_tree(&state, "general.language", "general", ui);
        assert_eq!(ui.left_sel.get(), lid, "树形图点击没有定位左列");
        assert_eq!(ui.right_sel.get(), rid, "树形图点击没有定位右列");
        locate_tree_from_path(&state, "general.language", ui);
        assert_eq!(ui.tree_sel.get(), tree_id, "左右列点击没有同步树形图");
        log.push_str(&format!("SELFTEST tree click -> left#{}/right#{}/tree#{}\n", ui.left_sel.get(), ui.right_sel.get(), ui.tree_sel.get()));
        // 段头等非键行点击也要定位对侧。
        let (sid, spath) = {
            let s = state.borrow();
            let r = s
                .left_all
                .iter()
                .find(|r| r.kind == Kind::Section && s.right_all.iter().any(|x| x.section == r.entry.section))
                .unwrap();
            (r.id, r.path.clone())
        };
        locate_right_from_left(&state, sid, &spath, ui);
        assert!(ui.right_sel.get() != usize::MAX, "段头点击没有定位到右列");
        log.push_str(&format!("SELFTEST section click {} -> right#{}\n", spath, ui.right_sel.get()));
    }
    let entry = state
        .borrow()
        .left_all
        .iter()
        .find(|r| r.path == "general.minimize_to_tray")
        .unwrap()
        .entry
        .clone();
    let comments_before = state
        .borrow()
        .right_all
        .iter()
        .filter(|r| r.kind == Kind::Comment)
        .count();
    add_to_right(&state, &entry);
    {
        let s = state.borrow();
        assert_eq!(s.right_all.iter().filter(|r| r.kind == Kind::Key).count(), 4);
        assert_eq!(
            s.right_all.iter().filter(|r| r.kind == Kind::Comment).count(),
            comments_before,
            "「修改」不应把默认配置的注释带进右列"
        );
        log.push_str(&format!(
            "SELFTEST added right_keys={}\n",
            s.right_all.iter().filter(|r| r.kind == Kind::Key).count()
        ));
    }
    save_user_and_backup(&state);
    let text = fs::read_to_string(&u).unwrap();
    assert!(text.contains("minimize_to_tray = false"));
    assert!(text.contains("language = \"en-US\""));
    assert!(text.contains("# 用户配置 —— 只写需要覆盖的项"));
    log.push_str(&format!("SELFTEST saved user file len={}\n", text.len()));

    let backup_dir = env::current_exe().unwrap().parent().unwrap().join("Backup");
    let backups: Vec<_> = fs::read_dir(&backup_dir)
        .map(|rd| rd.filter_map(Result::ok).collect::<Vec<_>>())
        .unwrap_or_default();
    assert!(!backups.is_empty(), "backup dir missing or empty");
    let name = backups[0].file_name().to_string_lossy().to_string();
    assert!(name.starts_with("config_Back_") && name.ends_with(".toml"));
    log.push_str(&format!("SELFTEST backup={}\n", name));
    // 右键菜单的删除动作：只删对应条目。
    let kid = state
        .borrow()
        .right_all
        .iter()
        .find(|r| r.path == "general.minimize_to_tray")
        .unwrap()
        .id;
    delete_right_entry(&state, kid);
    assert_eq!(
        state.borrow().right_all.iter().filter(|r| r.kind == Kind::Key).count(),
        3
    );
    log.push_str("SELFTEST context-menu delete OK\n");
    log.push_str("SELFTEST OK\n");
    // 恢复示例文件，保证下次自检仍从干净的 3 键配置开始。
    let _ = fs::write(&u, &original_user_text);

    let out = env::current_exe()
        .unwrap()
        .parent()
        .unwrap()
        .join("selftest.log");
    let _ = fs::write(out, log);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_matches_key_value_comment() {
        assert!(row_matches("language", "language = \"en-US\"", ""));
        assert!(row_matches("EN-US", "language = \"en-US\"", ""));
        assert!(row_matches("托盘", "minimize_to_tray = false", "# 最小化到托盘"));
        assert!(!row_matches("zzzz", "language = \"en-US\"", ""));
        assert!(row_matches("", "anything", "anything"));
    }

    #[test]
    fn tree_header_shows_section_path() {
        assert_eq!(
            header_section_name("schema.codetable.frequency"),
            "schema>codetable>frequency"
        );
        assert_eq!(header_section_name("schema"), "schema");
        assert_eq!(header_section_name(""), "(根)");
    }
}
