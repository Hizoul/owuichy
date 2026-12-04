use crate::highlight;
use conversation_model::Source;
use pulldown_cmark::{
    html, BlockQuoteKind, CodeBlockKind, CowStr, Event, LinkType, Options, Parser, Tag, TagEnd,
};

/// Everything the transcript can show: GFM tables, task lists, strikethrough
/// and alerts, plus footnotes and definition lists. Math is left out on
/// purpose: `$5 and $10` would parse as a formula.
fn markdown_options() -> Options {
    Options::ENABLE_TABLES
        | Options::ENABLE_TASKLISTS
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_GFM
        | Options::ENABLE_FOOTNOTES
        | Options::ENABLE_DEFINITION_LIST
}

pub fn render_markdown(markdown: &str) -> String {
    render_markdown_with_sources(markdown, &[])
}

pub fn render_markdown_with_sources(markdown: &str, sources: &[Source]) -> String {
    let options = markdown_options();
    let mut image_depth = 0_usize;
    let mut code_block_depth = 0_usize;
    let mut code_info = String::new();
    let mut code_buffer = String::new();
    let mut link_depth = 0_usize;
    let mut link_stack = Vec::new();
    let mut safe_events = Vec::new();
    let mut pending_citation_text = String::new();
    for event in Parser::new_ext(markdown, options) {
        if let Event::Text(text) = &event {
            if image_depth == 0 && code_block_depth == 0 && link_depth == 0 && !sources.is_empty() {
                pending_citation_text.push_str(text.as_ref());
                continue;
            }
        }
        if !pending_citation_text.is_empty() {
            push_text_with_citations(&pending_citation_text, sources, &mut safe_events);
            pending_citation_text.clear();
        }
        match &event {
            Event::Html(_) | Event::InlineHtml(_) => {}
            Event::Start(Tag::Image { .. }) => image_depth += 1,
            Event::End(TagEnd::Image) => image_depth = image_depth.saturating_sub(1),
            // Code blocks are collected and rendered as one highlighted box.
            Event::Start(Tag::CodeBlock(kind)) => {
                code_block_depth += 1;
                code_info = match kind {
                    CodeBlockKind::Fenced(info) => info.to_string(),
                    CodeBlockKind::Indented => String::new(),
                };
                code_buffer.clear();
            }
            Event::Text(text) if code_block_depth > 0 => code_buffer.push_str(text),
            Event::End(TagEnd::CodeBlock) => {
                code_block_depth = code_block_depth.saturating_sub(1);
                safe_events.push(Event::Html(CowStr::from(render_code_block(
                    &code_info,
                    &code_buffer,
                ))));
            }
            Event::Start(Tag::BlockQuote(Some(kind))) => {
                let (class, title) = alert_label(*kind);
                safe_events.push(event);
                safe_events.push(Event::Html(CowStr::from(format!(
                    "<p><span class=\"{class}\"><b>{title}</b></span></p>"
                ))));
            }
            Event::Start(Tag::Link { dest_url, .. }) => {
                let safe = is_safe_external_link(dest_url);
                link_stack.push(safe);
                link_depth += 1;
                if safe {
                    safe_events.push(event);
                }
            }
            Event::End(TagEnd::Link) => {
                link_depth = link_depth.saturating_sub(1);
                if link_stack.pop().unwrap_or(false) {
                    safe_events.push(event);
                }
            }
            _ if image_depth > 0 => match event {
                Event::Text(_) | Event::Code(_) | Event::SoftBreak | Event::HardBreak => {
                    safe_events.push(event)
                }
                _ => {}
            },
            _ => safe_events.push(event),
        }
    }
    if !pending_citation_text.is_empty() {
        push_text_with_citations(&pending_citation_text, sources, &mut safe_events);
    }
    let mut html_output = String::new();
    html::push_html(&mut html_output, linkify_bare_urls(safe_events).into_iter());
    style_for_rich_text(html_output)
}

/// Placeholder fill for code boxes. Qt paints CSS `background-color` (and cell
/// `bgcolor`) only behind the text lines, leaving the padding unfilled; a
/// table-level `bgcolor` fills the whole box. The renderer cannot know the
/// theme, so it emits this exact value and the QML side replaces it with the
/// live color (see `OTheme.paintCode`).
const CODE_FILL: &str = "#c0de01";

/// Qt's rich-text engine needs a few things spelled out that browsers infer:
/// table borders and padding, and a glyph for task-list checkboxes (it drops
/// `<input>`). Raw HTML from the model is discarded before this point, so every
/// literal tag below was produced by the renderer itself.
fn style_for_rich_text(html: String) -> String {
    html.replace(
        "<table>",
        "<table class=\"md\" border=\"1\" cellspacing=\"0\" cellpadding=\"6\">",
    )
    .replace(
        "<input disabled=\"\" type=\"checkbox\" checked=\"\"/>\n",
        "<span class=\"chk\">\u{2611}</span> ",
    )
    .replace(
        "<input disabled=\"\" type=\"checkbox\"/>\n",
        "<span class=\"chk\">\u{2610}</span> ",
    )
}

fn alert_label(kind: BlockQuoteKind) -> (&'static str, &'static str) {
    match kind {
        BlockQuoteKind::Note => ("al-note", "Note"),
        BlockQuoteKind::Tip => ("al-tip", "Tip"),
        BlockQuoteKind::Important => ("al-important", "Important"),
        BlockQuoteKind::Warning => ("al-warning", "Warning"),
        BlockQuoteKind::Caution => ("al-caution", "Caution"),
    }
}

/// One bordered box: a language label row (when the fence names one) above the
/// highlighted code. Colors come from classes the QML side styles per theme.
fn render_code_block(info: &str, code: &str) -> String {
    let language = highlight::language_name(info);
    let code = code.strip_suffix('\n').unwrap_or(code);
    let label = if language.is_empty() {
        String::new()
    } else {
        format!(
            "<tr><td class=\"head\">{}</td></tr>",
            escape_html_text(&language)
        )
    };
    // The filled table sits inside an unfilled, borderless wrapper. Inside a
    // list item Qt paints a table's background over the list indent too, which
    // shows as a grey tab left of the box; the wrapper takes that artifact
    // (invisible, it has no fill) and the code box stays clean at any depth.
    format!(
        "<table width=\"100%\" border=\"0\" cellspacing=\"0\" cellpadding=\"0\" style=\"margin-bottom: 10px;\"><tr><td><table class=\"code\" bgcolor=\"{CODE_FILL}\" width=\"100%\" border=\"1\" cellspacing=\"0\" cellpadding=\"8\">{label}<tr><td class=\"body\"><pre style=\"white-space: pre-wrap; margin: 0;\">{}</pre></td></tr></table></td></tr></table>",
        highlight::highlight(info, code)
    )
}

/// Turns bare `http(s)://` URLs in plain text into links. Text inside links,
/// code spans and code blocks is left alone.
fn linkify_bare_urls(events: Vec<Event<'_>>) -> Vec<Event<'_>> {
    let mut linked = Vec::with_capacity(events.len());
    let mut link_depth = 0_usize;
    for event in events {
        match &event {
            Event::Start(Tag::Link { .. }) => link_depth += 1,
            Event::End(TagEnd::Link) => link_depth = link_depth.saturating_sub(1),
            Event::Text(text)
                if link_depth == 0 && (text.contains("http://") || text.contains("https://")) =>
            {
                push_text_with_links(text, &mut linked);
                continue;
            }
            _ => {}
        }
        linked.push(event);
    }
    linked
}

fn push_text_with_links<'a>(text: &str, events: &mut Vec<Event<'a>>) {
    let mut rest = text;
    while let Some(start) = ["https://", "http://"]
        .iter()
        .filter_map(|scheme| rest.find(scheme))
        .min()
    {
        let tail = &rest[start..];
        let raw_end = tail
            .find(|c: char| c.is_whitespace() || matches!(c, '<' | '>' | '"'))
            .unwrap_or(tail.len());
        let url = trim_url_end(&tail[..raw_end]);
        let host_start = url.find("://").map_or(0, |at| at + 3);
        if url.len() <= host_start {
            // A scheme with no host ("see https://"): not a link.
            let consumed = start + raw_end.max(1);
            events.push(Event::Text(CowStr::from(rest[..consumed].to_owned())));
            rest = &rest[consumed..];
            continue;
        }
        if start > 0 {
            events.push(Event::Text(CowStr::from(rest[..start].to_owned())));
        }
        events.push(Event::Start(Tag::Link {
            link_type: LinkType::Inline,
            dest_url: CowStr::from(url.to_owned()),
            title: CowStr::from(""),
            id: CowStr::from(""),
        }));
        events.push(Event::Text(CowStr::from(url.to_owned())));
        events.push(Event::End(TagEnd::Link));
        rest = &rest[start + url.len()..];
    }
    if !rest.is_empty() {
        events.push(Event::Text(CowStr::from(rest.to_owned())));
    }
}

/// Sentence punctuation after a URL is not part of it; a closing bracket is
/// only part of it when the URL opened one.
fn trim_url_end(url: &str) -> &str {
    let mut end = url.len();
    while let Some(last) = url[..end].chars().next_back() {
        let trim = match last {
            '.' | ',' | ';' | ':' | '!' | '?' | '\'' => true,
            ')' => url[..end].matches('(').count() < url[..end].matches(')').count(),
            ']' => url[..end].matches('[').count() < url[..end].matches(']').count(),
            '}' => url[..end].matches('{').count() < url[..end].matches('}').count(),
            _ => false,
        };
        if !trim {
            break;
        }
        end -= last.len_utf8();
    }
    &url[..end]
}

fn push_text_with_citations<'a>(text: &str, sources: &[Source], events: &mut Vec<Event<'a>>) {
    let mut cursor = 0;
    let mut search_from = 0;
    while let Some(relative_start) = text[search_from..].find('[') {
        let start = search_from + relative_start;
        let digits_start = start + 1;
        let Some(relative_end) = text[digits_start..].find(']') else {
            break;
        };
        let end = digits_start + relative_end;
        let digits = &text[digits_start..end];
        // With structured sources present, exact in-range `[n]` tokens are citation markers.
        let source_index = digits.parse::<usize>().ok();
        let Some(source_index) = source_index.filter(|index| *index > 0 && *index <= sources.len())
        else {
            search_from = digits_start;
            continue;
        };
        let source = &sources[source_index - 1];
        if !is_safe_external_link(&source.url) {
            search_from = end + 1;
            continue;
        }

        if cursor < start {
            events.push(Event::Text(CowStr::from(text[cursor..start].to_owned())));
        }
        events.push(Event::Start(Tag::Link {
            link_type: LinkType::Inline,
            dest_url: CowStr::from(source.url.clone()),
            title: CowStr::from(""),
            id: CowStr::from(""),
        }));
        events.push(Event::Text(CowStr::from(text[start..=end].to_owned())));
        events.push(Event::End(TagEnd::Link));
        cursor = end + 1;
        search_from = cursor;
    }
    if cursor < text.len() {
        events.push(Event::Text(CowStr::from(text[cursor..].to_owned())));
    }
}

pub(crate) fn is_safe_external_link(destination: &str) -> bool {
    let lower = destination.to_ascii_lowercase();
    lower.starts_with("https://") || lower.starts_with("http://")
}

pub(crate) fn escape_html_text(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

/// Converts Markdown to single-line plain text for previews: markup is removed, whitespace is
/// collapsed, and the result is truncated to `max_chars` characters with an ellipsis.
pub fn plain_text_excerpt(markdown: &str, max_chars: usize) -> String {
    let options = markdown_options();
    let mut plain = String::new();
    for event in Parser::new_ext(markdown, options) {
        match event {
            Event::Text(text) | Event::Code(text) => {
                plain.push_str(&text);
            }
            Event::SoftBreak | Event::HardBreak | Event::Rule => plain.push(' '),
            Event::End(
                TagEnd::Paragraph | TagEnd::Heading(_) | TagEnd::Item | TagEnd::CodeBlock,
            ) => plain.push(' '),
            Event::End(TagEnd::TableCell) => plain.push(' '),
            _ => {}
        }
    }
    let collapsed = plain.split_whitespace().collect::<Vec<_>>().join(" ");
    if collapsed.chars().count() <= max_chars {
        return collapsed;
    }
    let mut truncated = collapsed
        .chars()
        .take(max_chars.saturating_sub(1))
        .collect::<String>();
    truncated.push('…');
    truncated
}

#[cfg(test)]
mod tests {
    use super::{plain_text_excerpt, render_markdown, render_markdown_with_sources};
    use conversation_model::Source;

    #[test]
    fn renders_commonmark_and_fenced_code_as_html() {
        let rendered =
            render_markdown("A **bold** summary.\n\n```rust\nfn answer() -> i32 { 42 }\n```");

        assert!(rendered.contains("<strong>bold</strong>"));
        assert!(rendered.contains("<table class=\"code\""), "{rendered}");
        assert!(rendered.contains(">rust</td>"), "{rendered}");
        assert!(
            rendered.contains("<span class=\"k\">fn</span>"),
            "{rendered}"
        );
        assert!(rendered.contains("-&gt;"), "{rendered}");
        assert!(!rendered.contains("<pre><code"));
    }

    #[test]
    fn code_blocks_without_a_language_are_boxed_but_unlabelled_and_unhighlighted() {
        let rendered = render_markdown("```\nplain <b>text</b>\n```");

        assert!(rendered.contains("<table class=\"code\""), "{rendered}");
        assert!(!rendered.contains("class=\"head\""), "{rendered}");
        assert!(!rendered.contains("<span class=\"k\""), "{rendered}");
        assert!(
            rendered.contains("plain &lt;b&gt;text&lt;/b&gt;"),
            "{rendered}"
        );
    }

    #[test]
    fn indented_code_blocks_are_boxed_too() {
        let rendered = render_markdown("Paragraph\n\n    indented code\n");

        assert!(rendered.contains("<table class=\"code\""), "{rendered}");
        assert!(rendered.contains("indented code"), "{rendered}");
    }

    #[test]
    fn code_block_inside_a_list_keeps_the_list_whole() {
        let rendered =
            render_markdown("1. Install:\n\n   ```sh\n   cargo build\n   ```\n\n2. Run it.\n");

        assert_eq!(rendered.matches("<ol>").count(), 1, "{rendered}");
        assert_eq!(rendered.matches("</ol>").count(), 1, "{rendered}");
        assert!(
            rendered.contains("<span class=\"f\">cargo</span>"),
            "{rendered}"
        );
    }

    #[test]
    fn model_supplied_html_in_code_is_escaped_not_executed() {
        let rendered = render_markdown("```html\n<script>alert(1)</script>\n```");

        assert!(!rendered.contains("<script>"), "{rendered}");
        assert!(rendered.contains("&lt;"), "{rendered}");
    }

    #[test]
    fn bare_urls_become_links_without_trailing_punctuation() {
        let rendered = render_markdown("See https://example.test/a?b=1, and (http://x.test/y).");

        assert!(
            rendered
                .contains("<a href=\"https://example.test/a?b=1\">https://example.test/a?b=1</a>,"),
            "{rendered}"
        );
        assert!(
            rendered.contains("(<a href=\"http://x.test/y\">http://x.test/y</a>)."),
            "{rendered}"
        );
    }

    #[test]
    fn urls_in_code_and_existing_links_are_not_relinked() {
        let rendered = render_markdown(
            "`https://in.code` [label](https://a.test) <https://auto.test>\n\n```\nhttps://in.block\n```",
        );

        assert!(
            rendered.contains("<code>https://in.code</code>"),
            "{rendered}"
        );
        assert_eq!(
            rendered
                .matches("<a href=\"https://a.test\">label</a>")
                .count(),
            1
        );
        assert!(!rendered.contains("href=\"https://in.block"), "{rendered}");
        assert_eq!(
            rendered.matches("href=\"https://auto.test\"").count(),
            1,
            "{rendered}"
        );
    }

    #[test]
    fn a_scheme_without_a_host_is_not_a_link_and_unsafe_schemes_stay_text() {
        let rendered = render_markdown("see https:// and ftp://x.test and javascript:alert(1)");

        assert!(!rendered.contains("<a "), "{rendered}");
        assert!(rendered.contains("ftp://x.test"));
    }

    #[test]
    fn tables_get_borders_and_task_lists_get_glyphs_for_qt() {
        let rendered =
            render_markdown("| a | b |\n|---|:-:|\n| 1 | 2 |\n\n- [x] done\n- [ ] todo\n");

        assert!(
            rendered.contains("<table class=\"md\" border=\"1\""),
            "{rendered}"
        );
        assert!(rendered.contains("\u{2611}"), "{rendered}");
        assert!(rendered.contains("\u{2610}"), "{rendered}");
        assert!(!rendered.contains("<input"), "{rendered}");
    }

    #[test]
    fn github_alerts_get_a_titled_blockquote() {
        let rendered = render_markdown("> [!WARNING]\n> Careful here.\n");

        assert!(rendered.contains("markdown-alert-warning"), "{rendered}");
        assert!(
            rendered.contains("<span class=\"al-warning\"><b>Warning</b></span>"),
            "{rendered}"
        );
        assert!(rendered.contains("Careful here."), "{rendered}");
    }

    #[test]
    fn footnotes_and_definition_lists_render() {
        let rendered = render_markdown("Claim[^1]\n\n[^1]: The note.\n\nTerm\n: Meaning\n");

        assert!(rendered.contains("The note."), "{rendered}");
        assert!(rendered.contains("<dl>"), "{rendered}");
        assert!(rendered.contains("<dd>"), "{rendered}");
    }

    #[test]
    fn code_boxes_carry_the_placeholder_fill_qml_replaces() {
        let rendered = render_markdown("```rust\nlet x = 1;\n```\n\n| a |\n|---|\n| 1 |\n");

        assert!(
            rendered.contains("<table class=\"code\" bgcolor=\"#c0de01\""),
            "{rendered}"
        );
        assert_eq!(
            rendered.matches("#c0de01").count(),
            1,
            "only code boxes are filled, not ordinary tables: {rendered}"
        );
    }

    #[test]
    fn dollar_amounts_are_not_treated_as_math() {
        let rendered = render_markdown("It costs $5 and then $10.");

        assert!(rendered.contains("It costs $5 and then $10."), "{rendered}");
    }

    #[test]
    fn strips_raw_html_remote_images_and_unsafe_link_targets() {
        let rendered = render_markdown(
            "![secret alt](https://remote.example/image.png) <script>alert(1)</script> [bad](javascript:alert(1))",
        );

        assert!(rendered.contains("secret alt"));
        assert!(!rendered.contains("remote.example"));
        assert!(!rendered.contains("<img"));
        assert!(!rendered.contains("<script"));
        assert!(!rendered.contains("javascript:"));
    }

    #[test]
    fn citation_inside_emphasis_preserves_markdown_formatting() {
        let source = Source {
            title: "Source".into(),
            url: "https://example.test/source".into(),
            snippet: None,
        };

        let rendered = render_markdown_with_sources("**Claim [1]**", &[source]);

        assert!(
            rendered
                .contains("<strong>Claim <a href=\"https://example.test/source\">[1]</a></strong>"),
            "{rendered}"
        );
    }

    #[test]
    fn only_single_in_range_source_numbers_are_linked() {
        let source = Source {
            title: "Source".into(),
            url: "https://example.test/source".into(),
            snippet: None,
        };

        let rendered = render_markdown_with_sources(
            "Year [2026], list [1, 2], missing [2], citation [1].",
            &[source],
        );

        assert!(rendered.contains(
            "Year [2026], list [1, 2], missing [2], citation <a href=\"https://example.test/source\">[1]</a>."
        ));
    }

    #[test]
    fn malformed_brackets_after_multibyte_text_do_not_break_later_citations() {
        let source = Source {
            title: "Source".into(),
            url: "https://example.test/source".into(),
            snippet: None,
        };

        let rendered = render_markdown_with_sources("é[no] [1]", &[source]);

        assert!(rendered.contains("é[no] <a href=\"https://example.test/source\">[1]</a>"));
    }

    #[test]
    fn plain_text_excerpt_strips_markdown_and_collapses_lines() {
        assert_eq!(
            plain_text_excerpt(
                "# Title\n\nSome **bold** and `code` [link](https://x.test) text.\n\n- item",
                200
            ),
            "Title Some bold and code link text. item"
        );
    }

    #[test]
    fn plain_text_excerpt_drops_inline_html_and_ellipsises_long_text() {
        assert_eq!(
            plain_text_excerpt("Before <span>x</span> after", 200),
            "Before x after"
        );
        assert_eq!(plain_text_excerpt("abcdefghij", 5), "abcd…");
    }
}
