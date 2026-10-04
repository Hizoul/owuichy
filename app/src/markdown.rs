use pulldown_cmark::{html, Event, Options, Parser, Tag, TagEnd};

pub fn render_markdown(markdown: &str) -> String {
    let options =
        Options::ENABLE_TABLES | Options::ENABLE_TASKLISTS | Options::ENABLE_STRIKETHROUGH;
    let mut image_depth = 0_usize;
    let mut link_stack = Vec::new();
    let events = Parser::new_ext(markdown, options).filter_map(|event| match &event {
        Event::Html(_) | Event::InlineHtml(_) => None,
        Event::Start(Tag::Image { .. }) => {
            image_depth += 1;
            None
        }
        Event::End(TagEnd::Image) => {
            image_depth = image_depth.saturating_sub(1);
            None
        }
        Event::Start(Tag::Link { dest_url, .. }) => {
            let safe = is_safe_external_link(dest_url);
            link_stack.push(safe);
            safe.then_some(event)
        }
        Event::End(TagEnd::Link) => link_stack.pop().unwrap_or(false).then_some(event),
        _ if image_depth > 0 => match event {
            Event::Text(_) | Event::Code(_) | Event::SoftBreak | Event::HardBreak => Some(event),
            _ => None,
        },
        _ => Some(event),
    });
    let mut html_output = String::new();
    html::push_html(&mut html_output, events);
    html_output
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

#[cfg(test)]
mod tests {
    use super::render_markdown;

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
}
