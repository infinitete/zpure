use gpui_kit::component::checkbox::Checkbox;

use super::*;

const PER_PAGE: usize = 30;

impl Workspace {
    pub(super) fn review(&self, p: Palette, cx: &Context<Self>) -> (Div, Option<Div>) {
        if let Some(Job::Scan(mode, progress)) = &self.job {
            let content = v_flex()
                .gap_4()
                .child(header(p, mode.title(), "只读扫描 · 可随时取消"))
                .child(
                    p.card()
                        .h(px(330.))
                        .items_center()
                        .justify_center()
                        .gap_5()
                        .child(
                            ProgressCircle::new("scanning")
                                .size(px(64.))
                                .color(p.accent)
                                .loading(true),
                        )
                        .child(bold(format!(
                            "已检查 {} 个文件和文件夹",
                            progress.visited.load(Relaxed)
                        )))
                        .child(
                            Button::new("cancel-scan")
                                .label("取消扫描")
                                .disabled(progress.cancelled.load(Relaxed))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.cancel_scan();
                                    cx.notify();
                                })),
                        ),
                );
            return (content, None);
        }
        let Some(report) = &self.report else {
            let content = v_flex()
                .gap_4()
                .child(header(
                    p,
                    Page::Review.title(),
                    "扫描后可逐项查看路径和清理影响",
                ))
                .child(
                    p.card()
                        .items_center()
                        .justify_center()
                        .h(px(280.))
                        .gap_4()
                        .child(tile(I::ScanSearch, p.accent))
                        .child(bold("本次启动后还没有扫描结果"))
                        .child(
                            Button::new("review-quick")
                                .primary()
                                .label(Mode::Quick.title())
                                .on_click(
                                    cx.listener(|this, _, _, cx| this.start_scan(Mode::Quick, cx)),
                                ),
                        ),
                );
            return (content, None);
        };
        let summary = report.summary();
        let content = self.review_report(report, &summary, p, cx);
        (content, Some(self.approval_bar(summary.selected, p, cx)))
    }

    fn review_report(
        &self,
        report: &Report,
        summary: &scan::Summary,
        p: Palette,
        cx: &Context<Self>,
    ) -> Div {
        let mode = report.mode;
        let detail = format!(
            "{}  ·  {}  ·  {:.1} 秒  ·  跳过 {} 个路径",
            date(report.at),
            mode.title(),
            report.seconds,
            report.skipped
        );
        let rescan = Button::new("rescan")
            .icon(I::RefreshCw)
            .label("重新扫描")
            .disabled(self.job.is_some())
            .on_click(cx.listener(move |this, _, _, cx| this.start_scan(mode, cx)));
        let mut result = v_flex()
            .gap_4()
            .child(header(p, Page::Review.title(), detail).child(rescan))
            .child(self.review_summary(summary, p, cx));
        if !self.failures.is_empty() {
            result = result.child(
                p.card()
                    .child(bold("以下项目未移动").text_color(p.warn))
                    .children(self.failures.iter().map(|failure| p.muted(failure.clone()))),
            );
        }
        if mode == Mode::Full {
            result = result.child(Self::usage_panel(report, p));
        }
        result = result.child(self.filters(summary, cx));
        let total_pages = summary.count(self.filter).div_ceil(PER_PAGE);
        if total_pages == 0 {
            return result.child(
                p.card()
                    .items_center()
                    .py_8()
                    .child(p.muted("没有符合条件的项目")),
            );
        }
        result
            .child(
                p.card().p_0().gap_0().overflow_hidden().children(
                    report
                        .filtered(self.filter)
                        .skip(self.page_num * PER_PAGE)
                        .take(PER_PAGE)
                        .map(|(index, item)| self.review_row(index, item, p, cx)),
                ),
            )
            .when(total_pages > 1, |el| {
                el.child(
                    h_flex()
                        .justify_center()
                        .gap_3()
                        .child(
                            Button::new("prev")
                                .label("上一页")
                                .disabled(self.page_num == 0)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.page_num = this.page_num.saturating_sub(1);
                                    cx.notify();
                                })),
                        )
                        .child(p.muted(format!("{} / {total_pages}", self.page_num + 1)))
                        .child(
                            Button::new("next")
                                .label("下一页")
                                .disabled(self.page_num + 1 >= total_pages)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.page_num += 1;
                                    cx.notify();
                                })),
                        ),
                )
            })
    }

    fn review_summary(&self, summary: &scan::Summary, p: Palette, cx: &Context<Self>) -> Div {
        let analyzing = matches!(self.job, Some(Job::Analyze));
        let engine = self.state.engine;
        let label = if engine == Engine::Local {
            "选择 AI 引擎".into()
        } else {
            format!("用 {} 分析", engine.name())
        };
        let note = if analyzing {
            "等待 AI 建议，当前选择不会改变…".into()
        } else if engine == Engine::Local {
            "本地规则仅预选可重建缓存。请先关闭相关应用，再确认清理。".into()
        } else {
            format!(
                "点击分析会向所选引擎发送最多 {} 项的类别、大小和修改时间间隔，不含文件名或路径。",
                ai::MAX_ITEMS
            )
        };
        let analyze = Button::new("analyze")
            .icon(I::Sparkles)
            .loading(analyzing)
            .disabled(self.job.is_some())
            .label(label)
            .on_click(cx.listener(|this, _, _, cx| this.analyze(cx)));
        let group_size = |group: Group, size| {
            v_flex()
                .child(p.muted(group.name()))
                .child(bold(bytes(size)).text_size(px(19.)))
        };
        let selection = v_flex().child(p.muted("已勾选大小")).child(
            bold(bytes(summary.selected.bytes))
                .text_size(px(24.))
                .text_color(p.accent),
        );
        let row = h_flex()
            .justify_between()
            .child(selection)
            .child(group_size(Group::Cache, summary.cache.bytes))
            .child(group_size(Group::Review, summary.review.bytes))
            .child(analyze);
        p.card()
            .gap_3()
            .child(row)
            .child(p.bar(
                ratio(summary.selected.bytes, summary.reviewable_bytes()),
                p.accent,
            ))
            .child(p.muted(note))
    }

    fn usage_panel(report: &Report, p: Palette) -> Div {
        let total = report.usage.iter().map(|(_, size)| size).sum();
        let rows = report
            .usage
            .iter()
            .take(6)
            .enumerate()
            .map(|(index, (path, size))| {
                let folder = path.clone();
                let open = Button::new(("usage", index))
                    .ghost()
                    .small()
                    .icon(I::FolderOpen)
                    .tooltip("在文件管理器中查看")
                    .on_click(move |_, _, cx| cx.reveal_path(&folder));
                h_flex()
                    .gap_4()
                    .child(p.muted(scan::path_label(path)).w(px(200.)).truncate())
                    .child(div().flex_1().child(p.bar(ratio(*size, total), p.blue)))
                    .child(bold(bytes(*size)).w(px(100.)).text_right())
                    .child(open)
            });
        p.card()
            .child(bold("磁盘根目录占用 · 前六项"))
            .child(p.muted(
                "按可读取文件的逻辑大小统计，跳过链接和其他文件系统。容量可能与系统用量不同。",
            ))
            .children(rows)
    }

    fn filters(&self, summary: &scan::Summary, cx: &Context<Self>) -> Div {
        let filters = [
            None,
            Some(Group::Cache),
            Some(Group::Review),
            Some(Group::Locked),
        ];
        h_flex()
            .gap_1()
            .children(filters.into_iter().enumerate().map(|(n, group)| {
                let label = group.map_or("全部", Group::name);
                let count = summary.count(group);
                Button::new(("filter", n))
                    .small()
                    .label(format!("{label}  {count}"))
                    .when(self.filter != group, |b| b.ghost())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.filter = group;
                        this.page_num = 0;
                        cx.notify();
                    }))
            }))
            .child(div().flex_1())
            .child(
                Button::new("select-caches")
                    .ghost()
                    .small()
                    .label("勾选缓存")
                    .disabled(self.job.is_some() || !summary.has_unselected_cache)
                    .on_click(cx.listener(|this, _, _, cx| {
                        if let Some(report) = &mut this.report {
                            for item in &mut report.items {
                                if item.group == Group::Cache {
                                    item.selected = true;
                                }
                            }
                            cx.notify();
                        }
                    })),
            )
            .child(
                Button::new("clear-selection")
                    .ghost()
                    .small()
                    .label("全不选")
                    .disabled(self.job.is_some() || summary.selected.count == 0)
                    .on_click(cx.listener(|this, _, _, cx| {
                        if let Some(report) = &mut this.report {
                            for item in &mut report.items {
                                item.selected = false;
                            }
                            cx.notify();
                        }
                    })),
            )
    }

    fn review_row(&self, index: usize, item: &scan::Item, p: Palette, cx: &Context<Self>) -> Div {
        let path = item.path.clone();
        let label = scan::path_label(&path);
        let tooltip = format!("定位 {label}");
        let color = match item.group {
            Group::Cache => p.ok,
            Group::Review => p.blue,
            Group::Locked => p.dim,
        };
        h_flex()
            .gap_3()
            .px_4()
            .py_3()
            .border_b_1()
            .border_color(p.line)
            .when(item.selected, |el| el.bg(p.accent.opacity(0.05)))
            .child(
                Checkbox::new(("select", index))
                    .accessibility_label(item.title.clone())
                    .checked(item.selected)
                    .disabled(!item.selectable() || self.job.is_some())
                    .on_change(cx.listener(move |this, checked, _, cx| {
                        if let Some(item) =
                            this.report.as_mut().and_then(|r| r.items.get_mut(index))
                            && item.selectable()
                            && this.job.is_none()
                        {
                            item.selected = *checked;
                            cx.notify();
                        }
                    })),
            )
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_1()
                    .child(
                        h_flex()
                            .gap_2()
                            .child(bold(item.title.clone()).min_w_0().truncate())
                            .child(badge(item.group.name(), color))
                            .when_some(item.days(), |el, days| {
                                let text = if days == 0 {
                                    "今天修改".into()
                                } else {
                                    format!("{days} 天前修改")
                                };
                                el.child(p.muted(text).text_size(px(12.)).flex_shrink_0())
                            }),
                    )
                    .child(p.muted(item.description))
                    .child(p.muted(label).truncate().text_size(px(12.)))
                    .when_some(item.advice.as_ref(), |el, note| {
                        el.child(p.muted(format!("AI 建议  ·  {note}")).text_color(p.blue))
                    }),
            )
            .child(bold(bytes(item.bytes())).flex_shrink_0())
            .child(
                Button::new(("protect", index))
                    .ghost()
                    .small()
                    .icon(if item.selectable() {
                        I::Shield
                    } else {
                        I::LockKeyhole
                    })
                    .tooltip(if item.selectable() {
                        "加入保护名单"
                    } else {
                        "已保护"
                    })
                    .disabled(!item.selectable() || self.job.is_some())
                    .on_click(cx.listener(move |this, _, _, cx| this.protect(index, cx))),
            )
            .child(
                Button::new(("reveal", index))
                    .ghost()
                    .small()
                    .icon(I::FolderOpen)
                    .tooltip(tooltip)
                    .on_click(move |_, _, cx| cx.reveal_path(&path)),
            )
    }

    fn approval_bar(&self, selected: scan::Totals, p: Palette, cx: &Context<Self>) -> Div {
        let count = selected.count;
        let size = bytes(selected.bytes);
        let cleaning = matches!(self.job, Some(Job::Clean { .. }));
        h_flex()
            .px_6()
            .py_3()
            .gap_4()
            .bg(p.panel)
            .border_t_1()
            .border_color(p.line)
            .flex_shrink_0()
            .child(
                v_flex()
                    .flex_1()
                    .child(bold(format!("已选 {count} 项  ·  {size}")))
                    .child(p.muted("包含其他筛选中的选择，清空回收站后才释放空间")),
            )
            .child(
                Button::new("approve")
                    .primary()
                    .icon(I::Trash)
                    .loading(cleaning)
                    .label(if cleaning {
                        "正在复核并移动"
                    } else {
                        "移至回收站"
                    })
                    .disabled(count == 0 || self.job.is_some())
                    .on_click(cx.listener(|this, _, window, cx| this.confirm(window, cx))),
            )
    }
}
