use super::*;

#[derive(Clone, Copy)]
enum Number {
    Threshold,
    Interval,
    Cooldown,
    Large,
}

impl Workspace {
    pub(super) fn guard(&self, p: Palette, cx: &Context<Self>) -> Div {
        let enabled = self.state.guard;
        let color = if enabled { p.ok } else { p.dim };
        let seconds = (self.next_check - now()).max(0);
        v_flex()
            .gap_4()
            .child(header(
                p,
                Page::Guard.title(),
                if self.stay_in_tray() {
                    "关闭窗口后会留在系统托盘，守护开启时继续检查主磁盘"
                } else {
                    "应用运行期间定时检查主磁盘，空间不足时发送系统通知"
                },
            ))
            .child(
                p.card().gap_5().child(
                    h_flex()
                        .gap_5()
                        .child(
                            h_flex()
                                .size(px(76.))
                                .rounded_full()
                                .justify_center()
                                .bg(color.opacity(0.1))
                                .child(symbol(
                                    if enabled {
                                        I::ShieldCheck
                                    } else {
                                        I::ShieldOff
                                    },
                                    38.,
                                    color,
                                )),
                        )
                        .child(
                            v_flex()
                                .flex_1()
                                .gap_2()
                                .child(bold(guard::status_label(enabled)).text_size(px(21.)))
                                .child(p.muted(format!(
                                    "每 {} 分钟检查一次，剩余空间不超过 {} GB 时提醒",
                                    self.state.interval_min, self.state.threshold_gb
                                )))
                                .child(
                                    h_flex()
                                        .gap_2()
                                        .child(
                                            Button::new("guard-toggle")
                                                .label(guard::toggle_label(enabled))
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.toggle_guard(cx)
                                                })),
                                        )
                                        .child(
                                            Button::new("check-now")
                                                .ghost()
                                                .disabled(self.checking)
                                                .label("立即检查")
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.check(true, cx)
                                                })),
                                        ),
                                ),
                        )
                        .when(enabled, |el| {
                            el.child(
                                ProgressCircle::new("guard-progress")
                                    .size(px(104.))
                                    .color(p.ok)
                                    .value(
                                        seconds as f32 / self.state.interval_seconds() as f32
                                            * 100.,
                                    )
                                    .child(
                                        v_flex()
                                            .items_center()
                                            .gap_1()
                                            .child(
                                                bold(format!(
                                                    "{:02}:{:02}",
                                                    seconds / 60,
                                                    seconds % 60
                                                ))
                                                .text_size(px(18.)),
                                            )
                                            .child(p.muted("下次检查").text_size(px(12.))),
                                    ),
                            )
                        }),
                ),
            )
            .child(
                h_flex()
                    .gap_3()
                    .child(
                        p.metric(
                            "当前可用",
                            self.disk
                                .as_ref()
                                .map_or_else(|| "—".into(), |d| bytes(d.free)),
                            I::HardDrive,
                            p.blue,
                        ),
                    )
                    .child(p.metric(
                        "提醒阈值",
                        format!("{} GB", self.state.threshold_gb),
                        I::Gauge,
                        p.accent,
                    ))
                    .child(p.metric(
                        "提醒冷却",
                        format!("{} 小时", self.state.cooldown_h),
                        I::Clock,
                        p.ok,
                    )),
            )
            .child(
                h_flex()
                    .justify_between()
                    .child(bold("活动记录").text_size(px(16.)))
                    .child(
                        Button::new("guard-settings")
                            .ghost()
                            .icon(I::Settings2)
                            .label("调整提醒")
                            .on_click(
                                cx.listener(|this, _, _, cx| this.navigate(Page::Settings, cx)),
                            ),
                    ),
            )
            .child(
                p.card()
                    .gap_0()
                    .py_2()
                    .when(self.state.events.is_empty(), |el| {
                        el.child(p.muted("尚无记录，扫描或检查磁盘后会显示在这里。").py_4())
                    })
                    .children(self.state.events.iter().map(|event| {
                        h_flex()
                            .gap_4()
                            .py_3()
                            .child(p.muted(date(event.at)).w(px(110.)))
                            .child(bold(event.kind.clone()).w(px(85.)))
                            .child(p.muted(event.message.clone()))
                    })),
            )
    }

    pub(super) fn performance(&self, p: Palette) -> Div {
        let content = v_flex().gap_4().child(header(
            p,
            Page::Performance.title(),
            "当前页面每秒采样 · 按进程名合并，展示内存占用前 15 项",
        ));
        let Some(stats) = &self.stats else {
            return content.child(p.card().child(p.muted("正在读取系统指标…")));
        };
        content
            .child(
                h_flex()
                    .gap_3()
                    .child(p.metric("CPU 使用率", format!("{:.1}%", stats.cpu), I::Cpu, p.blue))
                    .child(p.metric(
                        "内存使用率",
                        format!("{:.1}%", ratio(stats.ram, stats.total) * 100.),
                        I::MemoryStick,
                        p.accent,
                    ))
                    .child(p.metric(
                        "实时下载",
                        format!("{}/s", bytes(stats.download)),
                        I::ArrowDownToLine,
                        p.ok,
                    ))
                    .child(p.metric(
                        "实时上传",
                        format!("{}/s", bytes(stats.upload)),
                        I::ArrowUpRight,
                        p.blue,
                    )),
            )
            .child(
                p.card()
                    .child(
                        h_flex()
                            .justify_between()
                            .child(bold("物理内存"))
                            .child(p.muted(format!(
                                "已用 {}  /  {}",
                                bytes(stats.ram),
                                bytes(stats.total)
                            ))),
                    )
                    .child(p.bar(ratio(stats.ram, stats.total), p.accent)),
            )
            .child(
                p.card()
                    .gap_0()
                    .py_3()
                    .child(
                        h_flex()
                            .gap_3()
                            .py_2()
                            .child(p.muted("进程").flex_1())
                            .child(p.muted("CPU").w(px(86.)).text_right())
                            .child(p.muted("内存").w(px(112.)).text_right()),
                    )
                    .child(p.line())
                    .children(stats.apps.iter().map(|(name, ram, cpu)| {
                        h_flex()
                            .gap_3()
                            .py_2()
                            .child(div().flex_1().min_w_0().truncate().child(name.clone()))
                            .child(
                                div()
                                    .w(px(150.))
                                    .child(p.bar(ratio(*ram, stats.apps[0].1), p.blue)),
                            )
                            .child(p.muted(format!("{cpu:.1}%")).w(px(86.)).text_right())
                            .child(bold(bytes(*ram)).w(px(112.)).text_right())
                    })),
            )
    }

    pub(super) fn engines(&self, p: Palette, cx: &Context<Self>) -> Div {
        let detect = Button::new("detect")
            .ghost()
            .icon(I::RefreshCw)
            .label("重新检测")
            .loading(self.engines.is_empty())
            .disabled(self.engines.is_empty())
            .on_click(cx.listener(|this, _, _, cx| this.detect_engines(cx)));
        let title = header(
            p,
            Page::Engines.title(),
            "扫描始终在本地完成。仅在审查页主动请求分析时调用所选工具。",
        );
        let details = p
            .card()
            .child(bold("分析范围与权限"))
            .child(p.muted(
                "请先安装并登录相应 CLI。检测只查找可启动命令，不验证登录状态。分析会使用你的服务额度。",
            ))
            .child(p.muted(format!(
                "仅发送前 {} 个可选项的类别、大小和距修改天数。建议不会改变勾选状态或执行清理。",
                ai::MAX_ITEMS
            )))
            .when(self.report.is_some(), |el| {
                el.child(
                    Button::new("to-review")
                        .label("返回审查")
                        .on_click(cx.listener(|this, _, _, cx| this.navigate(Page::Review, cx))),
                )
            });
        v_flex()
            .gap_4()
            .child(title.child(detect))
            .children(
                Engine::ALL
                    .into_iter()
                    .enumerate()
                    .map(|(index, engine)| self.engine_row(index, engine, p, cx)),
            )
            .child(details)
    }

    fn engine_row(&self, index: usize, engine: Engine, p: Palette, cx: &Context<Self>) -> Div {
        let active = self.state.engine == engine;
        let installed = engine == Engine::Local || self.engines.contains(&engine);
        let note = match engine {
            Engine::Local => "无需联网或登录，依据缓存规则、文件大小和路径判断",
            Engine::Codex => "codex exec · 使用只读沙箱，关闭网页搜索",
            Engine::OpenCode => {
                "opencode run · 独立服务与不调用工具的分析代理，禁用工具、MCP、插件、技能和搜索"
            }
            Engine::ZCode => "zcode -p · 计划模式，禁用内置工具及会话控制工具",
            Engine::WorkBuddy => "codebuddy · 关闭工具，仅返回分析文本",
        };
        let icon = if engine == Engine::Local {
            I::HardDrive
        } else {
            I::Sparkles
        };
        let select = Button::new(("engine", index))
            .label(if active { "使用中" } else { "选择" })
            .disabled(active || !installed || self.job.is_some())
            .when(active, |b| b.ghost())
            .on_click(cx.listener(move |this, _, _, cx| {
                this.state.engine = engine;
                this.clear_advice();
                this.message = None;
                this.save(cx);
            }));
        h_flex()
            .p_4()
            .gap_4()
            .bg(p.panel)
            .border_1()
            .rounded(px(13.))
            .border_color(if active { p.accent } else { p.line })
            .child(tile(icon, if active { p.accent } else { p.dim }))
            .child(
                v_flex()
                    .flex_1()
                    .gap_1()
                    .child(bold(engine.name()).text_size(px(16.)))
                    .child(p.muted(note)),
            )
            .when(engine != Engine::Local && !self.engines.is_empty(), |el| {
                el.child(if installed {
                    badge("已检测到", p.ok)
                } else {
                    badge("未检测到", p.dim)
                })
            })
            .child(select)
    }

    fn number_row(&self, setting: Number, p: Palette, cx: &Context<Self>) -> Div {
        let (name, unit, value, choices): (_, _, _, &[u64]) = match setting {
            Number::Threshold => (
                "剩余空间提醒线",
                "GB",
                self.state.threshold_gb,
                &[5, 10, 15, 20, 30, 50, 100],
            ),
            Number::Interval => (
                "检查间隔",
                "分钟",
                self.state.interval_min,
                &[1, 5, 15, 30, 60, 120],
            ),
            Number::Cooldown => (
                "重复提醒间隔",
                "小时",
                self.state.cooldown_h,
                &[1, 3, 6, 12, 24],
            ),
            Number::Large => (
                "大文件与文件夹下限",
                "MB",
                self.state.scan.large_mb,
                &[10, 50, 100, 250, 500, 1000, 2000],
            ),
        };
        let lower = choices.iter().rev().find(|n| **n < value).copied();
        let higher = choices.iter().find(|n| **n > value).copied();
        let adjust = |increment, target: Option<u64>| {
            Button::new((if increment { "raise" } else { "lower" }, setting as usize))
                .small()
                .icon(if increment { I::Plus } else { I::Minus })
                .disabled(target.is_none() || self.job.is_some())
                .on_click(cx.listener(move |this, _, _, cx| {
                    let Some(target) = target else { return };
                    match setting {
                        Number::Threshold => {
                            this.state.threshold_gb = target;
                            if this.state.guard {
                                this.check(true, cx);
                            }
                        }
                        Number::Interval => {
                            this.state.interval_min = target;
                            this.next_check = now() + this.state.interval_seconds();
                        }
                        Number::Cooldown => this.state.cooldown_h = target,
                        Number::Large => {
                            this.state.scan.large_mb = target;
                            this.change_scope(cx);
                            return;
                        }
                    }
                    this.save(cx);
                }))
        };
        h_flex()
            .gap_2()
            .child(div().flex_1().child(name))
            .child(adjust(false, lower))
            .child(bold(format!("{value} {unit}")).w(px(94.)).text_center())
            .child(adjust(true, higher))
            .text_color(p.text)
    }

    fn directories(&self, protect: bool, p: Palette, cx: &Context<Self>) -> Div {
        let (label, hint, paths) = if protect {
            (
                "保护名单",
                "目录本身、内部文件和包含它的清理项都会被锁定。",
                &self.state.scan.protect,
            )
        } else {
            (
                "额外扫描目录",
                "选择主目录内的普通文件夹。大文件和子目录默认不勾选。",
                &self.state.scan.extra,
            )
        };
        p.card()
            .child(
                h_flex()
                    .gap_3()
                    .child(tile(
                        if protect {
                            I::FolderLock
                        } else {
                            I::FolderPlus
                        },
                        if protect { p.ok } else { p.blue },
                    ))
                    .child(
                        v_flex()
                            .flex_1()
                            .gap_1()
                            .child(bold(label))
                            .child(p.muted(hint)),
                    )
                    .child(
                        Button::new(if protect { "add-protect" } else { "add-extra" })
                            .label("添加目录")
                            .icon(I::Plus)
                            .disabled(self.job.is_some())
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.choose_directory(protect, cx)
                            })),
                    ),
            )
            .children(paths.iter().enumerate().map(|(index, path)| {
                h_flex()
                    .gap_3()
                    .child(
                        p.muted(scan::path_label(path))
                            .flex_1()
                            .min_w_0()
                            .truncate(),
                    )
                    .child(
                        Button::new((if protect { "unprotect" } else { "remove-extra" }, index))
                            .small()
                            .ghost()
                            .label("移除")
                            .disabled(self.job.is_some())
                            .on_click(cx.listener(move |this, _, _, cx| {
                                let dirs = if protect {
                                    &mut this.state.scan.protect
                                } else {
                                    &mut this.state.scan.extra
                                };
                                dirs.remove(index);
                                this.change_scope(cx);
                            })),
                    )
            }))
    }

    fn close_behavior(&self, p: Palette, cx: &Context<Self>) -> Div {
        let row = h_flex().gap_2().child(bold("关闭窗口时").flex_1());
        if !self.tray_available {
            return row.child(p.muted("系统托盘不可用，关闭窗口将退出应用"));
        }
        let options = [
            ("stay-in-tray", "留在托盘", true),
            ("exit-on-close", "退出应用", false),
        ];
        row.children(options.map(|(id, label, stay)| {
            Button::new(id)
                .label(label)
                .small()
                .when(self.state.close_to_tray == stay, |b| b.primary())
                .on_click(cx.listener(move |this, _, _, cx| {
                    if this.state.close_to_tray != stay {
                        this.state.close_to_tray = stay;
                        this.save(cx);
                    }
                }))
        }))
    }

    pub(super) fn settings(&self, p: Palette, cx: &Context<Self>) -> Div {
        let themes = [
            (Appearance::System, "跟随系统"),
            (Appearance::Light, "浅色"),
            (Appearance::Dark, "深色"),
        ];
        v_flex()
            .gap_4()
            .child(header(
                p,
                Page::Settings.title(),
                "更改自动保存在本机，调整扫描范围后需要重新扫描",
            ))
            .child(
                p.card().child(
                    h_flex().gap_2().child(bold("外观").flex_1()).children(
                        themes
                            .into_iter()
                            .enumerate()
                            .map(|(index, (appearance, label))| {
                                Button::new(("theme", index))
                                    .label(label)
                                    .small()
                                    .when(self.state.appearance == appearance, |b| b.primary())
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.state.appearance = appearance;
                                        this.apply_theme(window, cx);
                                        this.save(cx);
                                    }))
                            }),
                    ),
                ),
            )
            .child(p.card().child(self.close_behavior(p, cx)))
            .child(
                p.card().child(bold("空间提醒与扫描")).children(
                    [
                        Number::Threshold,
                        Number::Interval,
                        Number::Cooldown,
                        Number::Large,
                    ]
                    .map(|setting| self.number_row(setting, p, cx)),
                ),
            )
            .child(self.directories(true, p, cx))
            .child(self.directories(false, p, cx))
            .child(p.muted(format!(
                "配置与最近 100 条活动记录保存在 {}",
                self.config.display()
            )))
    }
}
