//! Markdown rendering pipeline: pulldown-cmark → syntect (class-based code
//! highlighting) → ammonia sanitization. Rendering happens at write time and the
//! resulting HTML is stored, so public reads serve pre-rendered HTML directly.

use pulldown_cmark::{CodeBlockKind, CowStr, Event, Options, Parser, Tag, TagEnd, html};
use syntect::html::{ClassStyle, ClassedHTMLGenerator};
use syntect::parsing::SyntaxSet;
use syntect::util::LinesWithEndings;

/// Renders markdown source into sanitized HTML.
pub trait MarkdownRenderer: Send + Sync {
    /// Render markdown to sanitized, highlighted HTML.
    fn render(&self, markdown: &str) -> String;
    /// Derive a plain-text excerpt (for list summaries) from markdown.
    fn excerpt(&self, markdown: &str, max_chars: usize) -> String;
}

/// Default renderer backed by pulldown-cmark + syntect.
pub struct PulldownSyntectRenderer {
    syntaxes: SyntaxSet,
}

impl PulldownSyntectRenderer {
    pub fn new() -> Self {
        Self {
            syntaxes: SyntaxSet::load_defaults_newlines(),
        }
    }

    fn options() -> Options {
        let mut o = Options::empty();
        o.insert(Options::ENABLE_TABLES);
        o.insert(Options::ENABLE_STRIKETHROUGH);
        o.insert(Options::ENABLE_FOOTNOTES);
        o.insert(Options::ENABLE_TASKLISTS);
        o
    }

    /// Highlight a fenced code block into class-based HTML. The frontend ships a
    /// CSS theme mapping syntect's scope classes to colors.
    fn highlight(&self, lang: &str, code: &str) -> String {
        let syntax = self
            .syntaxes
            .find_syntax_by_token(lang)
            .unwrap_or_else(|| self.syntaxes.find_syntax_plain_text());
        let mut generator =
            ClassedHTMLGenerator::new_with_class_style(syntax, &self.syntaxes, ClassStyle::Spaced);
        for line in LinesWithEndings::from(code) {
            // Best-effort: a malformed line shouldn't abort the whole render.
            let _ = generator.parse_html_for_line_which_includes_newline(line);
        }
        let inner = generator.finalize();
        let lang_class = if lang.is_empty() {
            String::new()
        } else {
            format!(" language-{lang}")
        };
        format!("<pre class=\"code{lang_class}\"><code>{inner}</code></pre>")
    }
}

impl Default for PulldownSyntectRenderer {
    fn default() -> Self {
        Self::new()
    }
}

impl MarkdownRenderer for PulldownSyntectRenderer {
    fn render(&self, markdown: &str) -> String {
        let parser = Parser::new_ext(markdown, Self::options());

        let mut events: Vec<Event> = Vec::new();
        let mut in_code: Option<String> = None;
        let mut code_buf = String::new();

        for event in parser {
            match event {
                Event::Start(Tag::CodeBlock(kind)) => {
                    let lang = match kind {
                        CodeBlockKind::Fenced(info) => {
                            info.split(',').next().unwrap_or("").trim().to_string()
                        }
                        CodeBlockKind::Indented => String::new(),
                    };
                    in_code = Some(lang);
                    code_buf.clear();
                }
                Event::Text(t) if in_code.is_some() => code_buf.push_str(&t),
                Event::End(TagEnd::CodeBlock) => {
                    let lang = in_code.take().unwrap_or_default();
                    let highlighted = self.highlight(&lang, &code_buf);
                    events.push(Event::Html(CowStr::from(highlighted)));
                    code_buf.clear();
                }
                other => events.push(other),
            }
        }

        let mut raw = String::new();
        html::push_html(&mut raw, events.into_iter());

        // Author-authored content is trusted, but sanitize as defense-in-depth.
        // Allow `class` on the elements syntect emits so highlighting survives.
        let mut cleaner = ammonia::Builder::default();
        cleaner.add_tag_attributes("code", ["class"]);
        cleaner.add_tag_attributes("pre", ["class"]);
        cleaner.add_tag_attributes("span", ["class"]);
        cleaner.clean(&raw).to_string()
    }

    fn excerpt(&self, markdown: &str, max_chars: usize) -> String {
        let parser = Parser::new_ext(markdown, Self::options());
        let mut text = String::new();
        for event in parser {
            match event {
                Event::Text(t) | Event::Code(t) => {
                    text.push_str(&t);
                    text.push(' ');
                }
                Event::SoftBreak | Event::HardBreak => text.push(' '),
                _ => {}
            }
            if text.len() >= max_chars * 2 {
                break;
            }
        }
        let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
        if text.chars().count() > max_chars {
            let truncated: String = text.chars().take(max_chars).collect();
            format!("{}…", truncated.trim_end())
        } else {
            text
        }
    }
}
