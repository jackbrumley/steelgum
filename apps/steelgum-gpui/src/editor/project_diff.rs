use gpui::{AnyElement, Div, Stateful, div, prelude::*, px};

use crate::ui::note;
use crate::ui::tokens::{ACCENT, DANGER_TEXT, DIFF_ADDED, MUTED, SPACE_2, TEXT, TYPE_CAPTION};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Header,
    Hunk,
    Context,
    Added,
    Removed,
}

#[derive(Debug, PartialEq, Eq)]
struct Row<'a> {
    kind: Kind,
    old: Option<usize>,
    new: Option<usize>,
    text: &'a str,
}

struct Range {
    next: usize,
    remaining: usize,
}

impl Range {
    fn parse(field: &str, prefix: char) -> Option<Self> {
        let value = field.strip_prefix(prefix)?;
        let (start, count) = value.split_once(',').unwrap_or((value, "1"));
        Some(Self {
            next: start.parse().ok()?,
            remaining: count.parse().ok()?,
        })
    }

    fn take(&mut self) -> Option<usize> {
        if self.remaining == 0 {
            return None;
        }
        let number = self.next;
        self.next = self.next.saturating_add(1);
        self.remaining -= 1;
        Some(number)
    }
}

fn parse_hunk(line: &str) -> Option<(Range, Range)> {
    let mut fields = line.strip_prefix("@@ ")?.split_ascii_whitespace();
    let old = Range::parse(fields.next()?, '-')?;
    let new = Range::parse(fields.next()?, '+')?;
    (fields.next()? == "@@").then_some((old, new))
}

fn rows(diff: &str) -> impl Iterator<Item = Row<'_>> {
    let mut hunk: Option<(Range, Range)> = None;
    diff.lines().map(move |text| {
        let mut row = Row {
            kind: Kind::Header,
            old: None,
            new: None,
            text,
        };
        if let Some(new_hunk) = parse_hunk(text) {
            hunk = Some(new_hunk);
            row.kind = Kind::Hunk;
        } else if let Some((old, new)) = &mut hunk {
            match text.as_bytes().first() {
                Some(b' ') => {
                    row.kind = Kind::Context;
                    row.old = old.take();
                    row.new = new.take();
                }
                Some(b'+') => {
                    row.kind = Kind::Added;
                    row.new = new.take();
                }
                Some(b'-') => {
                    row.kind = Kind::Removed;
                    row.old = old.take();
                }
                _ => {}
            }
            if old.remaining == 0 && new.remaining == 0 {
                hunk = None;
            }
        }
        row
    })
}

fn gutter(value: String) -> Div {
    div()
        .flex_none()
        .w(px(37.))
        .text_right()
        .pr(SPACE_2)
        .text_color(MUTED)
        .child(value)
}

pub(super) fn code_diff(text: &str, wrap: bool) -> AnyElement {
    code_diff_element(text, wrap).into_any_element()
}

fn code_diff_element(text: &str, wrap: bool) -> Stateful<Div> {
    const MAX_ROWS: usize = 600;
    let mut rows = rows(text);
    let content = div()
        .flex()
        .flex_col()
        .when(wrap, |content| content.w_full().min_w_0())
        .when(!wrap, |content| content.flex_none())
        .child(
            div()
                .flex()
                .child(gutter("Old".into()))
                .child(gutter("New".into()))
                .child(note("Content")),
        )
        .children(rows.by_ref().take(MAX_ROWS).map(|row| {
            let color = match row.kind {
                Kind::Added => DIFF_ADDED,
                Kind::Removed => DANGER_TEXT,
                Kind::Hunk => ACCENT,
                Kind::Context => TEXT,
                Kind::Header => MUTED,
            };
            let number =
                |number: Option<usize>| number.map_or_else(String::new, |line| line.to_string());
            div()
                .flex()
                .when(wrap, |row| row.w_full())
                .child(gutter(number(row.old)))
                .child(gutter(number(row.new)))
                .child(
                    div()
                        .text_color(color)
                        .when(wrap, |line| line.flex_1().min_w_0().whitespace_normal())
                        .when(!wrap, |line| line.flex_none().whitespace_nowrap())
                        .child(row.text.replace('\t', "    ")),
                )
        }))
        .when(rows.next().is_some(), |pane| {
            pane.child(note("Diff preview truncated."))
        });
    div()
        .id("code-diff")
        .w_full()
        .min_w_0()
        .text_size(TYPE_CAPTION)
        .font_family("monospace")
        .when(!wrap, |pane| {
            pane.flex().flex_col().items_start().overflow_x_scroll()
        })
        .child(content)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(target_os = "linux")]
    #[test]
    #[ignore = "requires an available Vulkan adapter"]
    fn renders_added_and_removed_lines_and_scrolls_with_wrapping_off() -> anyhow::Result<()> {
        use gpui::{
            AppContext, Context, HeadlessAppContext, Render, ScrollHandle, Window,
            current_headless_renderer, size,
        };
        use gpui_wgpu::CosmicTextSystem;
        use std::sync::Arc;

        struct DiffSample {
            scroll: ScrollHandle,
            wrap: bool,
            sample: String,
        }
        impl Render for DiffSample {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                div()
                    .size_full()
                    .bg(crate::ui::tokens::SHELL)
                    .p(SPACE_2)
                    .child(code_diff_element(&self.sample, self.wrap).track_scroll(&self.scroll))
            }
        }
        let mut app = HeadlessAppContext::with_platform(
            Arc::new(CosmicTextSystem::new("sans-serif")),
            Arc::new(()),
            current_headless_renderer,
        );
        let window = app.open_window(size(px(278.), px(310.)), |_, cx| {
            cx.new(|_| DiffSample {
                scroll: ScrollHandle::new(),
                wrap: true,
                sample: format!(
                    "@@ -3 +3 @@\n-{}\n+{}",
                    "old words ".repeat(15),
                    "new words ".repeat(15)
                ),
            })
        })?;
        let wrapped = app.capture_screenshot(window.into())?;
        app.update(|cx| {
            window.update(cx, |view, _, cx| {
                view.wrap = false;
                cx.notify();
            })
        })?;
        let unwrapped = app.capture_screenshot(window.into())?;
        let can_scroll =
            app.update(|cx| window.update(cx, |view, _, _| view.scroll.max_offset().x > px(0.)))?;
        assert!(can_scroll, "a long unwrapped line must be scrollable");
        let changed_colors = |image: &image::RgbaImage| {
            image.pixels().fold((0, 0), |(red, green), pixel| {
                let [r, g, b, _] = pixel.0.map(i16::from);
                (
                    red + usize::from(r - g > 28 && r - b > 24),
                    green + usize::from(g - r > 18 && g - b > 12),
                )
            })
        };
        let (red_wrap, green_wrap) = changed_colors(&wrapped);
        let (red_scroll, green_scroll) = changed_colors(&unwrapped);
        assert!(
            red_scroll > 0 && green_scroll > 0,
            "additions and removals must use different colors"
        );
        assert!(
            red_wrap + green_wrap > red_scroll + green_scroll,
            "wrapping should expose more of the long lines"
        );
        if let Some(directory) = std::env::var_os("STEELGUM_SNAPSHOT_DIR") {
            let directory = std::path::PathBuf::from(directory);
            std::fs::create_dir_all(&directory)?;
            wrapped.save(directory.join("steelgum-code-diff-wrapped.png"))?;
            unwrapped.save(directory.join("steelgum-code-diff-unwrapped.png"))?;
        }
        Ok(())
    }

    #[test]
    fn numbers_context_additions_and_removals_across_hunks() {
        let diff = "--- a/file\n+++ b/file\n@@ -8,2 +13,2 @@ fn\n old context\n-removed\n+added\n\\ No newline at end of file\n@@ -31,0 +38 @@\n+last";
        let actual: Vec<_> = rows(diff).map(|row| (row.kind, row.old, row.new)).collect();
        assert_eq!(
            actual,
            [
                (Kind::Header, None, None),
                (Kind::Header, None, None),
                (Kind::Hunk, None, None),
                (Kind::Context, Some(8), Some(13)),
                (Kind::Removed, Some(9), None),
                (Kind::Added, None, Some(14)),
                (Kind::Header, None, None),
                (Kind::Hunk, None, None),
                (Kind::Added, None, Some(38)),
            ]
        );
    }
}
