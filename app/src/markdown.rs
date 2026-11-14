use conversation_model::Source;
use pulldown_cmark::{html, CowStr, Event, LinkType, Options, Parser, Tag, TagEnd};

pub fn render_markdown(markdown: &str) -> String {
    render_markdown_with_sources(markdown, &[])
}

pub fn render_markdown_with_sources(markdown: &str, sources: &[Source]) -> String {
    let options =
        Options::ENABLE_TABLES | Options::ENABLE_TASKLISTS | Options::ENABLE_STRIKETHROUGH;
    let mut image_depth = 0_usize;
    let mut code_block_depth = 0_usize;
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
            Event::Start(Tag::CodeBlock(_)) => {
                code_block_depth += 1;
                safe_events.push(event);
            }
            Event::End(TagEnd::CodeBlock) => {
                code_block_depth = code_block_depth.saturating_sub(1);
                safe_events.push(event);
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
    html::push_html(&mut html_output, safe_events.into_iter());
    html_output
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
    let options =
        Options::ENABLE_TABLES | Options::ENABLE_TASKLISTS | Options::ENABLE_STRIKETHROUGH;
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
        assert!(rendered.contains("<pre><code"));
        assert!(rendered.contains("fn answer() -&gt; i32"));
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
