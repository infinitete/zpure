use super::*;
use crate::state::MB;
use gpui_kit::{component::Root, size, test::TestWindowExt as _};

fn fixture() -> (tempfile::TempDir, PathBuf, State) {
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path().canonicalize().unwrap();
    for (file, len) in [
        (".cache/pip/wheels/data", 46),
        (".npm/_cacache/node", 137),
        ("Downloads/Archive.zip", 839),
        ("Videos/录屏.mp4", 1540),
    ] {
        let path = home.join(file);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::File::create(path)
            .unwrap()
            .set_len(len * MB)
            .unwrap();
    }
    let state = State {
        guard: false,
        appearance: Appearance::Light,
        ..State::default()
    };
    (temp, home, state)
}

#[cfg(target_os = "linux")]
#[test]
#[ignore = "requires a Vulkan driver for GPUI's offscreen renderer"]
fn render_desktop() {
    use gpui_kit::{HeadlessAppContext, assets::AllAssets, platform};
    let mut cx = HeadlessAppContext::with_platform(
        platform::current_platform(true).text_system(),
        Arc::new(AllAssets),
        platform::current_headless_renderer,
    );
    cx.update(gpui_kit::init);
    let (_dir, home, state) = fixture();
    let mut workspace = None;
    let window = cx
        .open_window(size(px(1100.), px(776.)), |window, cx| {
            let view = cx
                .new(|cx| Workspace::new(home.clone(), home.join("state.json"), state, window, cx));
            workspace = Some(view.clone());
            cx.new(|cx| Root::new(view, window, cx))
        })
        .unwrap();
    let view = workspace.unwrap();
    cx.simulate_window_scale_factor_change(window.into(), 1.);
    cx.run_until_parked();
    for (idx, page) in [
        Page::Home,
        Page::Review,
        Page::Guard,
        Page::Engines,
        Page::Settings,
        Page::Performance,
        Page::Home,
        Page::Review,
    ]
    .into_iter()
    .enumerate()
    {
        cx.update_window(window.into(), |_, win, cx| {
            view.update(cx, |this, cx| {
                if idx == 1 {
                    this.start_scan(Mode::Quick, cx);
                }
                if idx == 2 {
                    this.state.guard = true;
                }
                if idx == 6 {
                    this.state.appearance = Appearance::Dark;
                    this.apply_theme(win, cx);
                }
                if idx == 7 {
                    this.confirm(win, cx);
                }
                this.navigate(page, cx);
            });
            win.render_frame(cx);
        })
        .unwrap();
        cx.run_until_parked();
        if idx == 7 {
            cx.advance_clock(Duration::from_millis(500));
            cx.run_until_parked();
            cx.update_window(window.into(), |_, win, cx| {
                assert!(win.has_active_dialog(cx))
            })
            .unwrap();
        }
        if page == Page::Performance {
            cx.advance_clock(Duration::from_secs(1));
            cx.run_until_parked();
        }
        cx.update_window(window.into(), |_, win, cx| win.render_frame(cx))
            .unwrap();
        cx.capture_screenshot(window.into())
            .unwrap()
            .save(format!("target/page-{idx}.png"))
            .unwrap();
    }
}

fn open_workspace(
    cx: &mut gpui_kit::TestAppContext,
    home: &std::path::Path,
    state: State,
) -> (gpui_kit::WindowHandle<Root>, gpui_kit::Entity<Workspace>) {
    cx.update(gpui_kit::init);
    let mut workspace = None;
    let window = cx.open_window(size(px(1100.), px(776.)), |window, cx| {
        let view = cx
            .new(|cx| Workspace::new(home.to_owned(), home.join("state.json"), state, window, cx));
        workspace = Some(view.clone());
        Root::new(view, window, cx)
    });
    let view = workspace.unwrap();
    (window, view)
}

#[gpui_kit::test]
fn clicking_review_keeps_files_until_confirmed(cx: &mut gpui_kit::TestAppContext) {
    let (_dir, home, state) = fixture();
    let (window, view) = open_workspace(cx, &home, state);
    cx.run_until_parked();
    cx.update_window(window.into(), |_, win, cx| {
        win.render_frame(cx);
        win.click("quick", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(window.into(), |_, win, cx| {
        win.render_frame(cx);
        assert_eq!(view.read(cx).page, Page::Review);
        assert_eq!(view.read(cx).report.as_ref().unwrap().selected().count(), 2);
        win.click(("filter", 2usize), cx);
        assert_eq!(view.read(cx).filter, Some(Group::Review));
        win.click(("select", 0usize), cx);
        assert_eq!(view.read(cx).report.as_ref().unwrap().selected().count(), 3);
        win.click("approve", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(window.into(), |_, win, cx| {
        win.render_frame(cx);
        assert!(win.has_active_dialog(cx));
        win.click("cancel", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(window.into(), |_, win, cx| {
        win.render_frame(cx);
        assert!(!win.has_active_dialog(cx));
        assert!(home.join("Videos/录屏.mp4").exists());
        assert!(home.join(".cache/pip/wheels/data").exists());
        win.click("clear-selection", cx);
        assert_eq!(view.read(cx).report.as_ref().unwrap().selected().count(), 0);
        win.click("select-caches", cx);
        win.click(("filter", 1usize), cx);
        win.click(("protect", 2usize), cx);
        let report = view.read(cx).report.as_ref().unwrap();
        assert_eq!(report.selected().count(), 1);
        assert_eq!(report.items[2].group, Group::Locked);
        win.click(("nav", 5usize), cx);
        win.click(("theme", 2usize), cx);
        win.click(("raise", 0usize), cx);
        let saved = State::load(&home.join("state.json")).unwrap();
        assert_eq!(saved.appearance, Appearance::Dark);
        assert_eq!(saved.threshold_gb, 20);
        assert_eq!(saved.scan.protect, vec![home.join(".npm/_cacache")]);
    })
    .unwrap();
}

#[gpui_kit::test]
fn second_page_uses_original_indices_and_preserves_other_selections(
    cx: &mut gpui_kit::TestAppContext,
) {
    let (_dir, home, mut state) = fixture();
    state.scan.large_mb = 1;
    for n in 0..29 {
        std::fs::File::create(home.join(format!("Downloads/item-{n:02}")))
            .unwrap()
            .set_len(MB)
            .unwrap();
    }
    let (window, view) = open_workspace(cx, &home, state);
    cx.update(|cx| view.update(cx, |this, cx| this.start_scan(Mode::Quick, cx)));
    cx.run_until_parked();
    cx.update_window(window.into(), |_, win, cx| {
        win.render_frame(cx);
        win.click(("filter", 2usize), cx);
        win.click(("select", 0usize), cx);
        view.update(cx, |this, cx| {
            this.page_num = 1;
            cx.notify();
        });
        win.render_frame(cx);
        // Two cache entries are hidden by the filter, so row 31 is item 32.
        win.click(("select", 32usize), cx);
        let report = view.read(cx).report.as_ref().unwrap();
        let summary = report.summary();
        assert_eq!(summary.count(Some(Group::Review)), 31);
        assert_eq!(summary.selected.count, 4);
        assert_eq!(summary.selected.bytes, (1540 + 137 + 46 + 1) * MB);
        assert_eq!(
            report.selected().last().unwrap().path,
            home.join("Downloads/item-28")
        );
        win.click(("filter", 1usize), cx);
        assert_eq!(view.read(cx).page_num, 0);
        win.click("approve", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(window.into(), |_, win, cx| {
        win.render_frame(cx);
        assert!(win.has_active_dialog(cx));
        win.click("cancel", cx);
        assert_eq!(view.read(cx).report.as_ref().unwrap().selected().count(), 4);
    })
    .unwrap();
}

#[gpui_kit::test]
fn switching_to_local_removes_old_advice_but_keeps_selection(cx: &mut gpui_kit::TestAppContext) {
    let (_dir, home, mut state) = fixture();
    state.engine = Engine::Codex;
    let (window, view) = open_workspace(cx, &home, state);
    cx.update(|cx| view.update(cx, |this, cx| this.start_scan(Mode::Quick, cx)));
    cx.run_until_parked();
    cx.update_window(window.into(), |_, win, cx| {
        view.update(cx, |this, cx| {
            let report = this.report.as_mut().unwrap();
            report.items[0].advice = Some("上次分析".into());
            this.navigate(Page::Engines, cx);
        });
        win.render_frame(cx);
        win.click(("engine", 0usize), cx);
        assert_eq!(view.read(cx).state.engine, Engine::Local);
        let report = view.read(cx).report.as_ref().unwrap();
        assert_eq!(report.selected().count(), 2);
        assert!(report.items.iter().all(|item| item.advice.is_none()));
    })
    .unwrap();
}

#[gpui_kit::test]
fn confirmation_rechecks_the_selected_snapshot(cx: &mut gpui_kit::TestAppContext) {
    let (_dir, home, state) = fixture();
    let (window, view) = open_workspace(cx, &home, state);
    cx.run_until_parked();
    cx.update_window(window.into(), |_, win, cx| {
        win.render_frame(cx);
        win.click("quick", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(window.into(), |_, win, cx| {
        win.render_frame(cx);
        win.click("clear-selection", cx);
        win.click(("select", 0usize), cx);
        win.click("approve", cx);
    })
    .unwrap();
    cx.run_until_parked();
    let path = home.join("Videos/录屏.mp4");
    std::fs::write(&path, "updated").unwrap();
    cx.update_window(window.into(), |_, win, cx| {
        win.render_frame(cx);
        win.click("ok", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update(|cx| {
        let app = view.read(cx);
        assert_eq!(app.state.moved, 0);
        assert_eq!(app.failures.len(), 1);
        assert!(app.failures[0].contains("已发生变化"));
    });
    assert_eq!(std::fs::read_to_string(path).unwrap(), "updated");
}
