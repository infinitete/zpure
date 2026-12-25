mod preferences;
mod review;

use gpui_kit::{
    Div, FontWeight, Hsla, InteractiveElement as _, IntoElement, ParentElement as _, Render,
    SharedString, StatefulInteractiveElement as _, Styled as _, TestSupportExt as _,
    assets::IconName as I,
    component::{
        ActiveTheme as _, Disableable as _, Icon, Sizable as _, TitleBar,
        button::{Button, ButtonVariants as _},
        h_flex,
        progress::ProgressCircle,
        v_flex,
    },
    div,
    prelude::FluentBuilder as _,
    relative,
};

use super::*;
use crate::state::date;

#[derive(Clone, Copy)]
struct Palette {
    bg: Hsla,
    side: Hsla,
    panel: Hsla,
    line: Hsla,
    text: Hsla,
    dim: Hsla,
    accent: Hsla,
    blue: Hsla,
    ok: Hsla,
    warn: Hsla,
}

impl Palette {
    fn new(dark: bool) -> Self {
        let pair = |light, night| rgb(if dark { night } else { light }).into();
        Self {
            bg: pair(0xf6f7fa, 0x191a1f),
            side: pair(0xedeff4, 0x202127),
            panel: pair(0xffffff, 0x26272e),
            line: pair(0xe2e5eb, 0x393b44),
            text: pair(0x212430, 0xf2f2f4),
            dim: pair(0x697183, 0xa9aeba),
            accent: pair(0xe26521, 0xff995e),
            blue: pair(0x3777d4, 0x7fb0ff),
            ok: pair(0x11845e, 0x54cf9b),
            warn: pair(0xc53d3d, 0xff8484),
        }
    }

    fn card(self) -> Div {
        v_flex()
            .flex_shrink_0()
            .bg(self.panel)
            .border_1()
            .border_color(self.line)
            .rounded(px(14.))
            .p(px(20.))
            .gap_3()
    }

    fn muted(self, label: impl Into<SharedString>) -> Div {
        div()
            .text_size(px(13.))
            .text_color(self.dim)
            .child(label.into())
    }

    fn line(self) -> Div {
        div().h(px(1.)).w_full().flex_shrink_0().bg(self.line)
    }

    fn bar(self, fraction: f32, color: Hsla) -> Div {
        div()
            .w_full()
            .h(px(6.))
            .bg(self.line)
            .rounded_full()
            .overflow_hidden()
            .child(
                div()
                    .h_full()
                    .rounded_full()
                    .bg(color)
                    .w(relative(fraction.clamp(0., 1.))),
            )
    }

    fn metric(
        self,
        name: &'static str,
        value: impl Into<SharedString>,
        icon: I,
        color: Hsla,
    ) -> Div {
        self.card()
            .flex_1()
            .min_w_0()
            .gap_2()
            .p_4()
            .child(
                h_flex()
                    .gap_2()
                    .child(symbol(icon, 15., color))
                    .child(self.muted(name)),
            )
            .child(bold(value).text_size(px(19.)).truncate())
    }
}

fn symbol(name: I, size: f32, color: Hsla) -> Icon {
    Icon::new(name).size(px(size)).text_color(color)
}

fn tile(name: I, color: Hsla) -> Div {
    h_flex()
        .size(px(36.))
        .rounded(px(10.))
        .justify_center()
        .flex_shrink_0()
        .bg(color.opacity(0.11))
        .child(symbol(name, 20., color))
}

fn bold(label: impl Into<SharedString>) -> Div {
    div().font_weight(FontWeight::SEMIBOLD).child(label.into())
}

fn badge(label: impl Into<SharedString>, color: Hsla) -> Div {
    div()
        .flex_shrink_0()
        .text_size(px(12.))
        .font_weight(FontWeight::MEDIUM)
        .px_2()
        .py(px(3.))
        .rounded(px(6.))
        .bg(color.opacity(0.1))
        .text_color(color)
        .child(label.into())
}

fn header(p: Palette, title: &str, subtitle: impl Into<SharedString>) -> Div {
    h_flex()
        .justify_between()
        .gap_3()
        .flex_shrink_0()
        .mb_1()
        .child(
            v_flex()
                .gap_1()
                .min_w_0()
                .child(bold(title.to_string()).text_size(px(25.)))
                .child(p.muted(subtitle).truncate()),
        )
}

fn row(label: &'static str, value: String, color: Hsla) -> Div {
    h_flex()
        .gap_2()
        .child(div().size(px(9.)).rounded(px(3.)).bg(color))
        .child(div().flex_1().child(label))
        .child(bold(value))
}

fn ratio(value: u64, total: u64) -> f32 {
    value as f32 / total.max(1) as f32
}

const PAGES: [(Page, I, &str); 6] = [
    (Page::Home, I::ChartPie, "概览"),
    (Page::Review, I::ListChecks, "清理审查"),
    (Page::Guard, I::ShieldCheck, "空间守护"),
    (Page::Performance, I::Activity, "性能与网速"),
    (Page::Engines, I::Sparkles, "AI 引擎"),
    (Page::Settings, I::SlidersHorizontal, "设置"),
];

impl Workspace {
    fn sidebar(&self, p: Palette, cx: &Context<Self>) -> Div {
        v_flex()
            .w(px(192.))
            .h_full()
            .flex_shrink_0()
            .bg(p.side)
            .border_r_1()
            .border_color(p.line)
            .px_3()
            .py_5()
            .gap_1()
            .child(
                h_flex()
                    .gap_3()
                    .px_2()
                    .mb_5()
                    .child(
                        h_flex()
                            .size(px(40.))
                            .justify_center()
                            .rounded(px(12.))
                            .bg(rgb(0xee7434))
                            .child(symbol(I::Cat, 26., rgb(0xffffff).into())),
                    )
                    .child(
                        v_flex()
                            .child(bold("Zpurge").text_size(px(19.)))
                            .child(p.muted("磁盘空间管理").text_size(px(12.))),
                    ),
            )
            .children(PAGES.iter().enumerate().map(|(n, &(page, icon, title))| {
                let active = self.page == page;
                h_flex()
                    .id(("nav", n))
                    .test_support()
                    .gap_3()
                    .px_3()
                    .h(px(41.))
                    .rounded(px(9.))
                    .cursor_pointer()
                    .hover(|s| s.bg(p.text.opacity(0.055)))
                    .when(active, |s| s.bg(p.panel).font_weight(FontWeight::SEMIBOLD))
                    .child(symbol(icon, 18., if active { p.accent } else { p.dim }))
                    .child(div().flex_1().child(title))
                    .when(page == Page::Guard && self.state.guard, |el| {
                        el.child(div().size(px(7.)).rounded_full().bg(p.ok))
                    })
                    .when(page == Page::Review, |el| {
                        el.when_some(self.report.as_ref(), |el, r| {
                            el.child(p.muted(r.items.len().to_string()))
                        })
                    })
                    .on_click(cx.listener(move |this, _, _, cx| this.navigate(page, cx)))
            }))
            .child(div().flex_1())
            .child(
                v_flex()
                    .gap_3()
                    .px_2()
                    .when_some(self.disk.as_ref(), |el, d| {
                        let low = self.state.is_low_space(d.free);
                        el.child(
                            h_flex()
                                .gap_2()
                                .child(symbol(I::HardDrive, 16., p.dim))
                                .child(p.muted("主磁盘"))
                                .child(div().flex_1())
                                .child(bold(bytes(d.free)).text_size(px(13.))),
                        )
                        .child(p.bar(
                            ratio(d.used(), d.total),
                            if low { p.warn } else { p.accent },
                        ))
                        .child(
                            p.muted(format!("可用空间 · 共 {}", bytes(d.total)))
                                .text_size(px(12.)),
                        )
                    }),
            )
    }

    fn disk_panel(&self, p: Palette) -> Div {
        let card = p.card().flex_1().min_w_0().justify_between();
        let Some(d) = self.disk.as_ref() else {
            return card
                .justify_center()
                .items_center()
                .child(p.muted(if self.checking {
                    "正在读取磁盘容量…"
                } else {
                    "磁盘容量不可用"
                }));
        };
        let low = self.state.is_low_space(d.free);
        let percent = 100. * ratio(d.used(), d.total);
        let color = if low { p.warn } else { p.accent };
        card.child(
            h_flex()
                .justify_between()
                .child(
                    h_flex()
                        .gap_2()
                        .child(symbol(I::HardDrive, 18., p.dim))
                        .child(bold("磁盘空间").text_size(px(16.))),
                )
                .child(if low {
                    badge("空间不足", p.warn)
                } else {
                    badge("空间充足", p.ok)
                }),
        )
        .child(
            h_flex()
                .gap_5()
                .py_2()
                .child(
                    ProgressCircle::new("disk-usage")
                        .size(px(100.))
                        .color(color)
                        .value(percent)
                        .accessibility_label("磁盘使用率")
                        .child(
                            v_flex()
                                .gap_1()
                                .items_center()
                                .child(bold(format!("{percent:.0}%")).text_size(px(23.)))
                                .child(p.muted("已用").text_size(px(12.))),
                        ),
                )
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .gap_1()
                        .child(p.muted("剩余可用"))
                        .child(bold(bytes(d.free)).text_size(px(28.)).truncate())
                        .child(p.muted(format!("提醒线  {} GB", self.state.threshold_gb))),
                ),
        )
        .child(p.line())
        .child(row("磁盘总量", bytes(d.total), p.dim))
        .child(row("已用空间", bytes(d.used()), color))
        .child(row(
            "可审查项目",
            self.report.as_ref().map_or_else(
                || "尚未扫描".into(),
                |r| bytes(r.summary().reviewable_bytes()),
            ),
            p.blue,
        ))
    }

    fn scan_card(&self, mode: Mode, p: Palette, cx: &Context<Self>) -> Div {
        let quick = mode == Mode::Quick;
        let (id, icon, color, note, action) = if quick {
            (
                "quick",
                I::Zap,
                p.accent,
                "检查常用缓存和个人目录中的大文件",
                "开始扫描",
            )
        } else {
            (
                "full",
                I::ScanSearch,
                p.blue,
                "统计磁盘各目录占用，深入检查主目录",
                "开始体检",
            )
        };
        p.card()
            .flex_1()
            .gap_2()
            .p_4()
            .justify_between()
            .child(
                h_flex()
                    .gap_3()
                    .child(tile(icon, color))
                    .child(bold(mode.title()).text_size(px(16.))),
            )
            .child(p.muted(note))
            .child(
                h_flex()
                    .justify_between()
                    .child(
                        p.muted(if quick {
                            "按规则筛查"
                        } else {
                            "耗时较长"
                        })
                        .text_size(px(12.)),
                    )
                    .child(
                        Button::new(id)
                            .label(action)
                            .when(quick, |b| b.primary())
                            .icon(I::ArrowRight)
                            .disabled(self.job.is_some())
                            .on_click(cx.listener(move |this, _, _, cx| this.start_scan(mode, cx))),
                    ),
            )
    }

    fn overview(&self, p: Palette, cx: &Context<Self>) -> Div {
        let recent =
            self.state.events.iter().find(|event| {
                [Mode::Quick.title(), Mode::Full.title()].contains(&event.kind.as_str())
            });
        let subtitle = self.disk.as_ref().map_or_else(
            || "主目录所在磁盘".into(),
            |d| {
                format!(
                    "主磁盘  {}   ·   总容量 {}   ·   {}",
                    d.mount.display(),
                    bytes(d.total),
                    if self.state.guard {
                        "守护中"
                    } else {
                        "守护已暂停"
                    }
                )
            },
        );
        v_flex()
            .gap_4()
            .child(
                header(p, "概览", subtitle).child(
                    Button::new("refresh")
                        .ghost()
                        .icon(I::RefreshCw)
                        .label("刷新")
                        .disabled(self.checking)
                        .on_click(cx.listener(|this, _, _, cx| this.check(true, cx))),
                ),
            )
            .child(
                h_flex()
                    .items_stretch()
                    .gap_4()
                    .h(px(321.))
                    .flex_shrink_0()
                    .child(self.disk_panel(p))
                    .child(
                        v_flex()
                            .gap_3()
                            .flex_1()
                            .min_w_0()
                            .child(self.scan_card(Mode::Quick, p, cx))
                            .child(self.scan_card(Mode::Full, p, cx)),
                    ),
            )
            .child(
                h_flex()
                    .gap_3()
                    .child(p.metric(
                        "上次扫描",
                        recent.map_or_else(|| "尚未扫描".into(), |event| date(event.at)),
                        I::Clock,
                        p.blue,
                    ))
                    .child(p.metric("累计移入回收站", bytes(self.state.moved), I::Trash, p.ok))
                    .child(p.metric("分析引擎", self.state.engine.name(), I::Sparkles, p.accent)),
            )
            .when_some(self.report.as_ref(), |el, report| {
                el.child(
                    h_flex()
                        .justify_between()
                        .child(bold("本次扫描占用最多的项目").text_size(px(16.)))
                        .child(
                            Button::new("open-report")
                                .ghost()
                                .small()
                                .label("查看审查")
                                .icon(I::ChevronRight)
                                .on_click(
                                    cx.listener(|this, _, _, cx| this.navigate(Page::Review, cx)),
                                ),
                        ),
                )
                .child(
                    p.card()
                        .py_1()
                        .gap_0()
                        .when(report.items.is_empty(), |el| {
                            el.child(p.muted("没有待审查项目").py_4())
                        })
                        .children(report.items.iter().take(5).map(|item| {
                            let color = match item.group {
                                Group::Cache => p.accent,
                                Group::Review => p.blue,
                                Group::Locked => p.dim,
                            };
                            h_flex()
                                .gap_3()
                                .py_3()
                                .child(symbol(I::Folder, 17., color))
                                .child(bold(item.title.clone()).flex_1().min_w_0().truncate())
                                .child(badge(item.group.name(), color))
                                .child(div().w(px(105.)).child(
                                    p.bar(ratio(item.bytes(), report.items[0].bytes()), color),
                                ))
                                .child(bold(bytes(item.bytes())).w(px(85.)).text_right())
                        })),
                )
            })
            .when(self.report.is_none(), |el| {
                el.child(bold("快速扫描范围").text_size(px(16.)).mt_1())
                    .child(
                        p.card()
                            .gap_3()
                            .py_4()
                            .child(
                                h_flex()
                                    .gap_3()
                                    .child(tile(I::Boxes, p.accent))
                                    .child(
                                        v_flex()
                                            .flex_1()
                                            .child(bold("应用与开发缓存"))
                                            .child(p.muted("浏览器、缩略图、npm、pip 等")),
                                    )
                                    .child(badge("可重建项默认勾选", p.accent)),
                            )
                            .child(p.line())
                            .child(
                                h_flex()
                                    .gap_3()
                                    .child(tile(I::Files, p.blue))
                                    .child(v_flex().flex_1().child(bold("个人文件与文件夹")).child(
                                        p.muted(format!(
                                            "下载、桌面、文档、视频等 · 至少 {} MB",
                                            self.state.scan.large_mb
                                        )),
                                    ))
                                    .child(badge("逐项确认", p.blue)),
                            ),
                    )
            })
    }
}

impl Render for Workspace {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = Palette::new(cx.theme().is_dark());
        let (content, footer) = match self.page {
            Page::Home => (self.overview(p, cx), None),
            Page::Review => self.review(p, cx),
            Page::Guard => (self.guard(p, cx), None),
            Page::Performance => (self.performance(p), None),
            Page::Engines => (self.engines(p, cx), None),
            Page::Settings => (self.settings(p, cx), None),
        };
        v_flex()
            .size_full()
            .text_size(px(14.))
            .text_color(p.text)
            .bg(p.bg)
            .child(TitleBar::new().bg(p.bg).child(div().flex_1()))
            .child(
                h_flex()
                    .w_full()
                    .items_stretch()
                    .flex_1()
                    .min_h_0()
                    .child(self.sidebar(p, cx))
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .when_some(self.message.as_ref(), |el, note| {
                                el.child(
                                    h_flex()
                                        .flex_shrink_0()
                                        .px_6()
                                        .py_1()
                                        .gap_2()
                                        .bg(p.blue.opacity(0.09))
                                        .child(symbol(I::Info, 16., p.blue))
                                        .child(div().flex_1().min_w_0().child(note.clone()))
                                        .child(
                                            Button::new("dismiss")
                                                .small()
                                                .ghost()
                                                .icon(I::X)
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.message = None;
                                                    cx.notify();
                                                })),
                                        ),
                                )
                            })
                            .when(self.job.is_some() && self.page != Page::Review, |el| {
                                el.child(
                                    Button::new("progress")
                                        .label("正在处理，查看进度")
                                        .icon(I::ArrowRight)
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.navigate(Page::Review, cx)
                                        })),
                                )
                            })
                            .child(
                                div()
                                    .id(("main-scroll", self.page as usize))
                                    .flex_1()
                                    .min_h_0()
                                    .overflow_y_scroll()
                                    .child(div().px(px(28.)).pt_4().pb_6().child(content)),
                            )
                            .children(footer),
                    ),
            )
    }
}
