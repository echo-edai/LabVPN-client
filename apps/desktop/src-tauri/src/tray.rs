//! 系统托盘：显示连接状态，提供一键连接、切换代理组和打开窗口。
//!
//! 菜单只建一次，之后就地更新文字和勾选。Windows 上替换整份菜单会销毁正在显示的那一份。
//! 状态来自事件而不是查询引擎：引擎启动时会长时间占用自己的锁。

use std::sync::Mutex;
use std::time::Duration;

use labvpn_core::config::Language;
use labvpn_core::rules::names;
use serde::Deserialize;
use tauri::menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem, Submenu};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Listener, Manager, Wry};
use tokio::sync::Notify;

use crate::commands::connect::{connect_outcome, restart_outcome};
use crate::dto::ProxyGroupInfo;
use crate::error::CommandError;
use crate::events;
use crate::services::orchestrator;
use crate::state::AppState;

const TRAY_ID: &str = "main";
const ID_RESTART: &str = "restart";
const ID_TOGGLE: &str = "toggle";
const ID_SHOW: &str = "show";
const ID_MORE: &str = "more";
const ID_SETTINGS: &str = "settings";
const ID_QUIT: &str = "quit";
/// 分隔代理组与节点名；名称里不会出现这个控制字符。
const SEPARATOR: char = '\u{1f}';
/// 单个代理组最多列出的选项，其余在窗口里选。
const MAX_CHOICES: usize = 60;
/// 代理组子菜单插在「状态、校内 VPN、分隔线、连接、重新连接」之后。
const FIRST_GROUP: usize = 5;
/// 一次连接会连发多个状态事件，合并后再更新菜单。
const SETTLE: Duration = Duration::from_millis(150);

/// 托盘关心的引擎状态。
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
struct EngineNow {
    state: String,
    running: bool,
    mode: Option<String>,
}

impl EngineNow {
    fn starting(&self) -> bool {
        self.state == "starting"
    }
}

/// 托盘关心的校内 VPN 状态事件。
#[derive(Debug, Clone, Default, Deserialize)]
struct VpnNow {
    state: String,
}

/// 校内 VPN 对用户意味着什么。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CampusNow {
    Off,
    Stopped,
    NotNeeded,
    SigningIn,
    Ready,
    Failed,
    DualReady,
    DualPartial,
}

impl CampusNow {
    /// 分别汇总两条出口，复旦在校内直连也属于可用。
    fn with_tongji(self, tongji: Self) -> Self {
        use CampusNow::*;
        match (self, tongji) {
            (SigningIn, _) | (_, SigningIn) => SigningIn,
            (Ready | NotNeeded, Ready) => DualReady,
            (Ready | NotNeeded, _) | (_, Ready) => DualPartial,
            (Failed, _) | (_, Failed) => Failed,
            _ => Stopped,
        }
    }

    /// `skipped` 表示当前在校内，按设置跳过 VPN。
    fn new(enabled: bool, state: &str, skipped: bool) -> Self {
        match state {
            _ if !enabled => Self::Off,
            "running" | "reusing" => Self::Ready,
            "detecting" | "starting" => Self::SigningIn,
            "error" => Self::Failed,
            _ if skipped => Self::NotNeeded,
            _ => Self::Stopped,
        }
    }
}

/// 生成菜单所需的当前状态。
struct Now {
    engine: EngineNow,
    campus: CampusNow,
    groups: Vec<ProxyGroupInfo>,
}

/// 菜单要显示的内容。
#[derive(Debug, Clone, PartialEq, Eq)]
struct View {
    tooltip: String,
    status: String,
    campus: &'static str,
    toggle: &'static str,
    restart: &'static str,
    can_restart: bool,
    groups: Vec<GroupView>,
    show: &'static str,
    settings: &'static str,
    quit: &'static str,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct GroupView {
    name: String,
    choices: Vec<Choice>,
    /// 选项过多时，打开窗口查看全部的菜单文字
    more: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Choice {
    name: String,
    selected: bool,
}

impl Choice {
    fn new(name: &str, selected: bool) -> Self {
        Self {
            name: name.to_string(),
            selected,
        }
    }
}

fn view(language: Language, now: &Now) -> View {
    let text = |zh: &'static str, en: &'static str| match language {
        Language::ZhCn => zh,
        Language::EnUs => en,
    };
    let engine = &now.engine;
    let status = match engine.state.as_str() {
        "running" => {
            let mode = if engine.mode.as_deref() == Some("tun") {
                text("所有软件", "All apps")
            } else {
                text("只有浏览器等软件", "Browsers and similar apps only")
            };
            format!("{} · {mode}", text("已连接", "Connected"))
        }
        "starting" => text("正在连接…", "Connecting…").to_string(),
        "error" => text("连接异常", "Connection error").to_string(),
        _ => text("未连接", "Disconnected").to_string(),
    };
    let campus = match now.campus {
        CampusNow::Off => text("校园网：未启用", "Campus: off"),
        CampusNow::Stopped => text("校园网：未连接", "Campus: not connected"),
        CampusNow::NotNeeded => text("校园网：在校内，无需连接", "Campus: not needed on campus"),
        CampusNow::SigningIn => text("校园网：正在登录…", "Campus: signing in…"),
        CampusNow::Ready => text("校园网：已连接", "Campus: connected"),
        CampusNow::Failed => text("校园网：异常", "Campus: error"),
        CampusNow::DualReady => text("复旦与同济均可用", "Fudan and Tongji ready"),
        CampusNow::DualPartial => text("双校 VPN 仅一校可用", "Only one campus ready"),
    };
    let toggle = if engine.running {
        text("断开", "Disconnect")
    } else if engine.starting() {
        text("取消", "Cancel")
    } else {
        text("连接", "Connect")
    };
    View {
        tooltip: format!("LabVPN · {status}\n{campus}"),
        status,
        campus,
        toggle,
        restart: text("重新连接", "Reconnect"),
        can_restart: engine.running && !engine.starting(),
        groups: if engine.running {
            group_views(language, &now.groups)
        } else {
            Vec::new()
        },
        show: text("显示 LabVPN", "Show LabVPN"),
        settings: text("打开设置", "Open settings"),
        quit: text("退出 LabVPN", "Quit LabVPN"),
    }
}

/// 可手动切换的代理组，按界面上的顺序排列。
fn group_views(language: Language, groups: &[ProxyGroupInfo]) -> Vec<GroupView> {
    let order = names::all_groups();
    // GLOBAL 不参与规则分流，校内组随校园网检测自动切换。
    let mut shown: Vec<&ProxyGroupInfo> = groups
        .iter()
        .filter(|group| {
            group.kind == "Selector"
                && !matches!(
                    group.name.as_str(),
                    "GLOBAL" | names::GROUP_CAMPUS | names::GROUP_TONGJI
                )
        })
        .collect();
    shown.sort_by_key(|group| {
        order
            .iter()
            .position(|name| *name == group.name)
            .unwrap_or(order.len())
    });
    shown
        .into_iter()
        .map(|group| {
            let current = group.now.as_deref();
            let mut choices: Vec<Choice> = group
                .all
                .iter()
                .map(|name| Choice::new(name, current == Some(name)))
                .collect();
            let total = choices.len();
            if total > MAX_CHOICES {
                // 当前节点排在后面时也要列出，否则看不出选了谁。
                let tail = choices.split_off(MAX_CHOICES);
                if let Some(selected) = tail.into_iter().find(|choice| choice.selected) {
                    choices[MAX_CHOICES - 1] = selected;
                }
            }
            GroupView {
                name: group.name.clone(),
                choices,
                more: (total > MAX_CHOICES).then(|| match language {
                    Language::ZhCn => format!("在窗口中查看全部 {total} 项…"),
                    Language::EnUs => format!("Show all {total} in the window…"),
                }),
            }
        })
        .collect()
}

/// 菜单项对应的操作。
#[derive(Debug, PartialEq, Eq)]
enum Click {
    Toggle,
    Restart,
    Show,
    Settings,
    Quit,
    Select { group: String, name: String },
}

impl Click {
    fn parse(id: &str) -> Option<Self> {
        match id {
            ID_RESTART => Some(Self::Restart),
            ID_TOGGLE => Some(Self::Toggle),
            ID_SHOW | ID_MORE => Some(Self::Show),
            ID_SETTINGS => Some(Self::Settings),
            ID_QUIT => Some(Self::Quit),
            _ => {
                let (group, name) = id.split_once(SEPARATOR)?;
                Some(Self::Select {
                    group: group.to_string(),
                    name: name.to_string(),
                })
            }
        }
    }
}

fn choice_id(group: &str, name: &str) -> String {
    format!("{group}{SEPARATOR}{name}")
}

/// 菜单文字里单个 & 是快捷键标记，要写两个才会显示出来。
fn label(name: &str) -> String {
    name.replace('&', "&&")
}

impl GroupView {
    /// 只有勾选不同的两份菜单不需要重建。
    fn same_items(&self, other: &Self) -> bool {
        self.name == other.name
            && self.more == other.more
            && self
                .choices
                .iter()
                .map(|choice| &choice.name)
                .eq(other.choices.iter().map(|choice| &choice.name))
    }
}

/// 已建好的菜单项，只在主线程更新。
struct Menus {
    menu: Menu<Wry>,
    status: MenuItem<Wry>,
    campus: MenuItem<Wry>,
    toggle: MenuItem<Wry>,
    restart: MenuItem<Wry>,
    show: MenuItem<Wry>,
    settings: MenuItem<Wry>,
    quit: MenuItem<Wry>,
    groups: Vec<GroupMenu>,
}

struct GroupMenu {
    view: GroupView,
    menu: Submenu<Wry>,
    choices: Vec<CheckMenuItem<Wry>>,
}

impl GroupMenu {
    fn new(app: &AppHandle, view: &GroupView) -> tauri::Result<Self> {
        let menu = Submenu::new(app, label(&view.name), true)?;
        let mut choices = Vec::with_capacity(view.choices.len());
        for choice in &view.choices {
            let item = CheckMenuItem::with_id(
                app,
                choice_id(&view.name, &choice.name),
                label(&choice.name),
                true,
                choice.selected,
                None::<&str>,
            )?;
            menu.append(&item)?;
            choices.push(item);
        }
        if let Some(more) = &view.more {
            menu.append(&PredefinedMenuItem::separator(app)?)?;
            menu.append(&MenuItem::with_id(app, ID_MORE, more, true, None::<&str>)?)?;
        }
        Ok(Self {
            view: view.clone(),
            menu,
            choices,
        })
    }
}

impl Menus {
    fn new(app: &AppHandle, view: &View) -> tauri::Result<Self> {
        let item = |id: &str, text: &str, enabled: bool| {
            MenuItem::with_id(app, id, text, enabled, None::<&str>)
        };
        let status = item("status", &view.status, false)?;
        let campus = item("campus", view.campus, false)?;
        let toggle = item(ID_TOGGLE, view.toggle, true)?;
        let restart = item(ID_RESTART, view.restart, view.can_restart)?;
        let show = item(ID_SHOW, view.show, true)?;
        let settings = item(ID_SETTINGS, view.settings, true)?;
        let quit = item(ID_QUIT, view.quit, true)?;
        let line = || PredefinedMenuItem::separator(app);
        let menu = Menu::with_items(
            app,
            &[
                &status,
                &campus,
                &line()?,
                &toggle,
                &restart,
                &line()?,
                &show,
                &settings,
                &line()?,
                &quit,
            ],
        )?;
        Ok(Self {
            menu,
            status,
            campus,
            toggle,
            restart,
            show,
            settings,
            quit,
            groups: Vec::new(),
        })
    }

    fn update(&mut self, app: &AppHandle, view: &View) -> tauri::Result<()> {
        self.status.set_text(&view.status)?;
        self.campus.set_text(view.campus)?;
        self.toggle.set_text(view.toggle)?;
        self.restart.set_text(view.restart)?;
        self.restart.set_enabled(view.can_restart)?;
        self.show.set_text(view.show)?;
        self.settings.set_text(view.settings)?;
        self.quit.set_text(view.quit)?;
        let same = self.groups.len() == view.groups.len()
            && self
                .groups
                .iter()
                .zip(&view.groups)
                .all(|(shown, group)| shown.view.same_items(group));
        if !same {
            for group in self.groups.drain(..) {
                self.menu.remove(&group.menu)?;
            }
            for (index, group) in view.groups.iter().enumerate() {
                let group = GroupMenu::new(app, group)?;
                self.menu.insert(&group.menu, FIRST_GROUP + index)?;
                self.groups.push(group);
            }
        }
        // 点击会让系统先改勾选，切换失败或重复点当前项时要改回来，因此每次都写。
        for (shown, group) in self.groups.iter().zip(&view.groups) {
            for (item, choice) in shown.choices.iter().zip(&group.choices) {
                item.set_checked(choice.selected)?;
            }
        }
        Ok(())
    }
}

/// 托盘的运行状态（Tauri 管理）。
struct Tray {
    engine: Mutex<EngineNow>,
    vpn: Mutex<VpnNow>,
    changed: Notify,
    menus: Mutex<Menus>,
}

impl Tray {
    fn engine(&self) -> EngineNow {
        self.engine
            .lock()
            .map(|guard| guard.clone())
            .unwrap_or_default()
    }

    fn vpn(&self) -> VpnNow {
        self.vpn
            .lock()
            .map(|guard| guard.clone())
            .unwrap_or_default()
    }

    fn show(&self, app: &AppHandle, view: &View) -> tauri::Result<()> {
        if let Ok(mut menus) = self.menus.lock() {
            menus.update(app, view)?;
        }
        if let Some(icon) = app.tray_by_id(TRAY_ID) {
            icon.set_tooltip(Some(&view.tooltip))?;
        }
        Ok(())
    }
}

/// 没有托盘图标时不能隐藏窗口，否则找不回来。
pub fn exists(app: &AppHandle) -> bool {
    app.try_state::<Tray>().is_some()
}

/// 缺少托盘库时，创建图标会让整个程序崩溃，所以先试着加载。
#[cfg(target_os = "linux")]
fn supported() -> bool {
    [
        c"libayatana-appindicator3.so.1",
        c"libappindicator3.so.1",
        c"libayatana-appindicator3.so",
        c"libappindicator3.so",
    ]
    .iter()
    .any(|name| !unsafe { libc::dlopen(name.as_ptr(), libc::RTLD_LAZY) }.is_null())
}

#[cfg(not(target_os = "linux"))]
fn supported() -> bool {
    true
}

/// 创建托盘并跟随状态更新。
pub fn setup(app: &AppHandle) -> tauri::Result<()> {
    if !supported() {
        app.state::<AppState>().logs.warn(
            "tray",
            "系统缺少 libayatana-appindicator3，不显示托盘图标，关闭窗口时直接退出",
        );
        return Ok(());
    }
    let language = app.state::<AppState>().config_snapshot().ui.language;
    let first = view(
        language,
        &Now {
            engine: EngineNow::default(),
            campus: CampusNow::Stopped,
            groups: Vec::new(),
        },
    );
    let menus = Menus::new(app, &first)?;
    let mut builder = TrayIconBuilder::with_id(TRAY_ID)
        .menu(&menus.menu)
        .tooltip(&first.tooltip)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| {
            if let Some(click) = Click::parse(event.id.as_ref()) {
                clicked(app, click);
            }
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                crate::show_main_window(tray.app_handle());
            }
        });
    if let Some(icon) = app.default_window_icon().cloned() {
        builder = builder.icon(icon);
    }
    builder.build(app)?;
    app.manage(Tray {
        engine: Mutex::default(),
        vpn: Mutex::default(),
        changed: Notify::new(),
        menus: Mutex::new(menus),
    });

    let handle = app.clone();
    app.listen_any(events::ENGINE_STATUS, move |event| {
        if let Ok(status) = serde_json::from_str(event.payload()) {
            if let Ok(mut engine) = handle.state::<Tray>().engine.lock() {
                *engine = status;
            }
            refresh(&handle);
        }
    });
    let handle = app.clone();
    app.listen_any(events::VPN_STATUS, move |event| {
        if let Ok(status) = serde_json::from_str(event.payload()) {
            if let Ok(mut vpn) = handle.state::<Tray>().vpn.lock() {
                *vpn = status;
            }
            refresh(&handle);
        }
    });
    for event in [
        events::CAMPUS_STATUS,
        events::PROXY_SELECTED,
        events::TONGJI_STATUS,
    ] {
        let handle = app.clone();
        app.listen_any(event, move |_| refresh(&handle));
    }
    refresh(app);
    tauri::async_runtime::spawn(follow(app.clone()));
    Ok(())
}

/// 状态、配置或代理组变化后重新生成菜单。
pub fn refresh(app: &AppHandle) {
    if let Some(tray) = app.try_state::<Tray>() {
        tray.changed.notify_one();
    }
}

async fn follow(app: AppHandle) {
    loop {
        app.state::<Tray>().changed.notified().await;
        tokio::time::sleep(SETTLE).await;
        let state = app.state::<AppState>();
        let config = state.config_snapshot();
        let engine = app.state::<Tray>().engine();
        let on_campus = state
            .last_campus()
            .await
            .is_some_and(|status| status.on_campus);
        let campus = CampusNow::new(
            config.campus_vpn.enabled,
            &app.state::<Tray>().vpn().state,
            on_campus && config.campus_vpn.skip_when_on_campus,
        );
        let campus = if let Some(tongji) = crate::services::dual::status(&state, &config).await {
            campus.with_tongji(CampusNow::new(true, &tongji.state, false))
        } else {
            campus
        };
        let groups = if engine.running {
            state.engine.proxy_groups().await.unwrap_or_default()
        } else {
            Vec::new()
        };
        let shown = view(
            config.ui.language,
            &Now {
                engine,
                campus,
                groups,
            },
        );
        let handle = app.clone();
        let _ = app.run_on_main_thread(move || {
            if let Err(err) = handle.state::<Tray>().show(&handle, &shown) {
                log::warn!("更新托盘菜单失败: {err}");
            }
        });
    }
}

fn clicked(app: &AppHandle, click: Click) {
    match click {
        Click::Show => crate::show_main_window(app),
        Click::Settings => {
            crate::show_main_window(app);
            let _ = app.emit_to("main", events::NAVIGATE_SETTINGS, ());
        }
        Click::Quit => app.exit(0),
        Click::Toggle | Click::Restart => {
            tauri::async_runtime::spawn(toggle(app.clone(), click == Click::Restart));
        }
        Click::Select { group, name } => {
            tauri::async_runtime::spawn(select(app.clone(), group, name));
        }
    }
}

/// 已连接时断开，正在连接时取消，否则连接。
async fn toggle(app: AppHandle, restart: bool) {
    let state = app.state::<AppState>();
    let engine = app.state::<Tray>().engine();
    if !restart && (engine.running || engine.starting()) {
        if let Err(err) = orchestrator::disconnect(state.inner()).await {
            report(&app, err);
        }
        return;
    }
    let epoch = state.disconnect_epoch.current();
    let result = if restart {
        restart_outcome(state.inner()).await
    } else {
        connect_outcome(state.inner()).await
    };
    match result {
        Ok(outcome) => {
            // 校内 VPN 失败不会中断连接，但用户要能看到原因。
            if (outcome.vpn.enabled && outcome.vpn.state == "error")
                || outcome
                    .tongji
                    .as_ref()
                    .is_some_and(|vpn| vpn.state == "error")
            {
                crate::show_main_window(&app);
            }
            events::emit(&app, events::TRAY_CONNECTED, outcome);
        }
        // 用户自己取消的连接不是失败。
        Err(err) if err.code == "lifecycle" && state.disconnect_epoch.current() != epoch => {}
        Err(err) => report(&app, err),
    }
}

async fn select(app: AppHandle, group: String, name: String) {
    let state = app.state::<AppState>();
    if let Err(err) = crate::services::nodes::select_group(&state, &group, name).await {
        report(&app, err);
    }
    refresh(&app);
}

/// 托盘上看不到失败原因，打开窗口提示。
fn report(app: &AppHandle, err: CommandError) {
    app.state::<AppState>().logs.error(
        "tray",
        format!("托盘操作失败：{}", crate::services::vpn::safe_error(&err)),
    );
    crate::show_main_window(app);
    events::emit(app, events::TRAY_FAILED, err);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn engine(state: &str, mode: Option<&str>) -> EngineNow {
        EngineNow {
            state: state.into(),
            running: state == "running",
            mode: mode.map(str::to_string),
        }
    }

    fn group(name: &str, kind: &str, now: &str, all: &[&str]) -> ProxyGroupInfo {
        ProxyGroupInfo {
            name: name.into(),
            kind: kind.into(),
            now: Some(now.into()),
            all: all.iter().map(|item| item.to_string()).collect(),
            delay: None,
        }
    }

    fn now(engine: EngineNow, campus: CampusNow) -> Now {
        Now {
            engine,
            campus,
            groups: Vec::new(),
        }
    }

    #[test]
    fn shows_the_connection_state_in_the_chosen_language() {
        for (state, mode, zh, en) in [
            ("idle", None, "未连接", "Disconnected"),
            ("starting", None, "正在连接…", "Connecting…"),
            (
                "running",
                Some("tun"),
                "已连接 · 所有软件",
                "Connected · All apps",
            ),
            (
                "running",
                Some("systemProxy"),
                "已连接 · 只有浏览器等软件",
                "Connected · Browsers and similar apps only",
            ),
            ("error", None, "连接异常", "Connection error"),
        ] {
            for (language, expected) in [(Language::ZhCn, zh), (Language::EnUs, en)] {
                let shown = view(language, &now(engine(state, mode), CampusNow::Off));
                assert_eq!(shown.status, expected, "{state} {mode:?}");
                assert!(shown.tooltip.contains(expected), "{}", shown.tooltip);
            }
        }
    }

    #[test]
    fn offers_the_action_that_fits_the_state() {
        for (state, zh, en) in [
            ("idle", "连接", "Connect"),
            ("error", "连接", "Connect"),
            ("starting", "取消", "Cancel"),
            ("running", "断开", "Disconnect"),
        ] {
            let current = now(engine(state, None), CampusNow::Off);
            assert_eq!(view(Language::ZhCn, &current).toggle, zh, "{state}");
            assert_eq!(view(Language::EnUs, &current).toggle, en, "{state}");
        }
    }

    /// 核心停止没有得到确认时仍算运行中，要让用户能再点一次断开。
    #[test]
    fn an_unconfirmed_stop_can_be_retried() {
        let mut unconfirmed = engine("error", None);
        unconfirmed.running = true;
        let shown = view(Language::ZhCn, &now(unconfirmed, CampusNow::Off));
        assert_eq!(shown.status, "连接异常");
        assert_eq!(shown.toggle, "断开");
    }

    #[test]
    fn reports_both_campus_states() {
        use CampusNow::*;
        assert_eq!(NotNeeded.with_tongji(Ready), DualReady);
        assert_eq!(Ready.with_tongji(Failed), DualPartial);
        assert_eq!(Failed.with_tongji(Ready), DualPartial);
        assert_eq!(Failed.with_tongji(Failed), Failed);
        assert_eq!(Ready.with_tongji(SigningIn), SigningIn);
    }

    #[test]
    fn shows_the_campus_vpn_state() {
        for (campus, zh, en) in [
            (CampusNow::Off, "校园网：未启用", "Campus: off"),
            (
                CampusNow::Stopped,
                "校园网：未连接",
                "Campus: not connected",
            ),
            (
                CampusNow::NotNeeded,
                "校园网：在校内，无需连接",
                "Campus: not needed on campus",
            ),
            (
                CampusNow::SigningIn,
                "校园网：正在登录…",
                "Campus: signing in…",
            ),
            (CampusNow::Ready, "校园网：已连接", "Campus: connected"),
            (CampusNow::Failed, "校园网：异常", "Campus: error"),
        ] {
            let current = now(engine("running", Some("tun")), campus);
            assert_eq!(view(Language::ZhCn, &current).campus, zh);
            assert_eq!(view(Language::EnUs, &current).campus, en);
            assert!(view(Language::ZhCn, &current).tooltip.contains(zh));
        }
    }

    #[test]
    fn campus_state_comes_from_settings_events_and_location() {
        for (enabled, state, skipped, expected) in [
            (false, "running", false, CampusNow::Off),
            (true, "stopped", false, CampusNow::Stopped),
            (true, "stopped", true, CampusNow::NotNeeded),
            (true, "detecting", false, CampusNow::SigningIn),
            (true, "starting", false, CampusNow::SigningIn),
            (true, "running", true, CampusNow::Ready),
            (true, "reusing", false, CampusNow::Ready),
            (true, "error", true, CampusNow::Failed),
        ] {
            assert_eq!(
                CampusNow::new(enabled, state, skipped),
                expected,
                "{enabled} {state} {skipped}"
            );
        }
    }

    #[test]
    fn lists_switchable_groups_in_the_familiar_order() {
        let mut current = now(engine("running", Some("tun")), CampusNow::Ready);
        // 控制接口按名称排序返回，且包含不参与分流或自动切换的组。
        current.groups = vec![
            group("GLOBAL", "Selector", "DIRECT", &["DIRECT"]),
            group(names::GROUP_AUTO, "URLTest", "香港 01", &["香港 01"]),
            group("自建组", "Selector", "DIRECT", &["DIRECT", "REJECT"]),
            group(names::GROUP_CAMPUS, "Selector", names::PROXY_FDU, &[]),
            group(names::GROUP_FINAL, "Selector", "DIRECT", &["DIRECT"]),
            group(
                names::GROUP_PROXY,
                "Selector",
                "香港 01",
                &[names::GROUP_AUTO, "DIRECT", "香港 01"],
            ),
        ];
        let shown = view(Language::ZhCn, &current).groups;
        assert_eq!(
            shown.iter().map(|group| &group.name).collect::<Vec<_>>(),
            [names::GROUP_PROXY, names::GROUP_FINAL, "自建组"]
        );
        assert_eq!(
            shown[0].choices,
            [
                Choice::new(names::GROUP_AUTO, false),
                Choice::new("DIRECT", false),
                Choice::new("香港 01", true),
            ]
        );
        assert_eq!(shown[0].more, None);
    }

    #[test]
    fn groups_are_only_offered_while_connected() {
        let mut current = now(engine("starting", None), CampusNow::SigningIn);
        current.groups = vec![group(names::GROUP_FINAL, "Selector", "DIRECT", &["DIRECT"])];
        assert!(view(Language::ZhCn, &current).groups.is_empty());
    }

    #[test]
    fn a_long_node_list_is_shortened_but_keeps_the_current_node() {
        let nodes: Vec<String> = (1..=100).map(|index| format!("节点 {index:03}")).collect();
        let all: Vec<&str> = nodes.iter().map(String::as_str).collect();
        let mut current = now(engine("running", Some("tun")), CampusNow::Ready);
        for selected in ["节点 002", "节点 099"] {
            current.groups = vec![group(names::GROUP_PROXY, "Selector", selected, &all)];
            let shown = view(Language::ZhCn, &current).groups.remove(0);
            assert_eq!(shown.choices.len(), MAX_CHOICES);
            assert_eq!(
                shown
                    .choices
                    .iter()
                    .filter(|choice| choice.selected)
                    .count(),
                1
            );
            assert!(shown.choices.contains(&Choice::new(selected, true)));
            assert_eq!(shown.more.as_deref(), Some("在窗口中查看全部 100 项…"));
        }
        assert_eq!(
            view(Language::EnUs, &current).groups[0].more.as_deref(),
            Some("Show all 100 in the window…")
        );
    }

    #[test]
    fn fixed_items_follow_the_language() {
        let current = now(engine("idle", None), CampusNow::Off);
        let shown = view(Language::ZhCn, &current);
        assert_eq!(
            (shown.show, shown.settings, shown.quit),
            ("显示 LabVPN", "打开设置", "退出 LabVPN")
        );
        let shown = view(Language::EnUs, &current);
        assert_eq!(
            (shown.show, shown.settings, shown.quit),
            ("Show LabVPN", "Open settings", "Quit LabVPN")
        );
    }

    #[test]
    fn a_click_names_the_action() {
        assert_eq!(Click::parse(ID_RESTART), Some(Click::Restart));
        assert_eq!(Click::parse(ID_TOGGLE), Some(Click::Toggle));
        assert_eq!(Click::parse(ID_SHOW), Some(Click::Show));
        assert_eq!(Click::parse(ID_MORE), Some(Click::Show));
        assert_eq!(Click::parse(ID_SETTINGS), Some(Click::Settings));
        assert_eq!(Click::parse(ID_QUIT), Some(Click::Quit));
        assert_eq!(Click::parse("status"), None);
        // 节点名可以包含空格、冒号和斜杠。
        let id = choice_id(names::GROUP_PROXY, "HK: 01/倍率 0.5");
        assert_eq!(
            Click::parse(&id),
            Some(Click::Select {
                group: names::GROUP_PROXY.into(),
                name: "HK: 01/倍率 0.5".into(),
            })
        );
    }

    /// 菜单文字里单个 & 表示快捷键标记，节点名要原样显示。
    #[test]
    fn an_ampersand_in_a_name_is_shown_as_is() {
        assert_eq!(label("AT&T 01"), "AT&&T 01");
        assert_eq!(label("香港 01"), "香港 01");
    }

    #[test]
    fn reads_the_state_events() {
        let status = crate::dto::EngineStatus {
            state: "running".into(),
            mode: Some("tun".into()),
            running: true,
            ..crate::dto::EngineStatus::idle(7897, 9097)
        };
        let payload = serde_json::to_string(&status).unwrap();
        assert_eq!(
            serde_json::from_str::<EngineNow>(&payload).unwrap(),
            engine("running", Some("tun"))
        );
    }
}
