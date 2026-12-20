//! Fenced code blocks → `lstlisting` / `minted`, with language mapping.
//! PlantUML blocks are dispatched to the `plantuml` submodule.
//!
//! External listings can be loaded from a file by adding `file=path`,
//! `include=path`, or `src=path` to the info string. The path is resolved
//! relative to the Markdown file. The block body is ignored.
//!
//! Image-like external listings are supported through `render_image_block`
//! when the image title carries a `#lst:` label.

use crate::config::Config;
use crate::log;
use comrak::nodes::NodeCodeBlock;
use std::fs;
use std::path::Path;

use super::plantuml::{parse_plantuml_info, render_plantuml_block};
use super::state::RenderState;
use super::util::format_caption;

struct CodeInfo {
    lang: String,
    file: Option<String>,
    label: Option<String>,
    caption: Option<String>,
}

pub(crate) fn render_code_block(
    code: &NodeCodeBlock,
    out: &mut String,
    cfg: &Config,
    state: &RenderState<'_>,
) {
    let literal = code.literal.trim_end();
    let first_token = code.info.split_whitespace().next().unwrap_or("");

    if first_token.eq_ignore_ascii_case("plantuml") {
        let rest = code
            .info
            .split_once(char::is_whitespace)
            .map(|(_, r)| r.trim())
            .unwrap_or("");
        let (render, label, size, caption) =
            parse_plantuml_info(rest, &cfg.style.default_figure_width);
        if render {
            render_plantuml_block(code, out, cfg, state, label, &size, caption);
        } else {
            emit_listing(
                literal,
                "plantuml",
                label.as_deref(),
                caption.as_deref(),
                out,
                cfg,
            );
        }
        return;
    }

    let info = parse_code_info(&code.info);
    if let Some(file) = &info.file {
        if !literal.is_empty() {
            log::warn(&format!(
                "code block has file={} and non-empty content; content ignored",
                file
            ));
        }
        emit_code_file_listing(
            file,
            &info.lang,
            info.label.as_deref(),
            info.caption.as_deref(),
            out,
            cfg,
            state,
        );
    } else {
        emit_listing(
            literal,
            &info.lang,
            info.label.as_deref(),
            info.caption.as_deref(),
            out,
            cfg,
        );
    }
}

pub(crate) fn emit_code_file_listing(
    file: &str,
    lang: &str,
    label: Option<&str>,
    caption: Option<&str>,
    out: &mut String,
    cfg: &Config,
    state: &RenderState<'_>,
) {
    let path = Path::new(file);
    let full_path = if path.is_absolute() {
        path.to_path_buf()
    } else {
        state.md_dir.join(path)
    };

    match fs::read_to_string(&full_path) {
        Ok(raw) => {
            let raw = if let Some(stripped) = raw.strip_prefix('\u{feff}') {
                stripped.to_string()
            } else {
                raw
            };
            let content = raw.replace("\r\n", "\n");
            let effective_lang = if lang.trim().is_empty() {
                language_from_path(&full_path)
            } else {
                lang.to_string()
            };
            emit_listing(
                content.trim_end(),
                &effective_lang,
                label,
                caption,
                out,
                cfg,
            );
        }
        Err(e) => {
            log::warn(&format!(
                "failed to read code listing {}: {}",
                full_path.display(),
                e
            ));
            let msg = format!("File not found: {}", full_path.display());
            emit_listing(&msg, "", label, caption, out, cfg);
        }
    }
}

fn parse_code_info(info: &str) -> CodeInfo {
    let tokens = split_info_tokens(info);
    let mut lang = String::new();
    let mut idx = 0;

    if !tokens.is_empty() && !tokens[0].starts_with('#') && !tokens[0].contains('=') {
        lang = tokens[0].clone();
        idx = 1;
    }

    let mut file = None;
    let mut label = None;
    let mut caption_tokens = Vec::new();

    for tok in &tokens[idx..] {
        if let Some(raw) = raw_file_value(tok) {
            let path = unquote(raw);
            if path.trim().is_empty() {
                log::warn("empty `file=`/`include=`/`src=` value in code block info");
            } else {
                file = Some(path);
            }
            continue;
        }

        if let Some(l) = tok.strip_prefix("#lst:") {
            label = Some(format!("lst:{}", l));
        } else if tok.starts_with('#') && !tok.starts_with("#!") {
            log::warn(&format!("unknown code-block tag '{}' — ignored", tok));
        } else {
            caption_tokens.push(tok.as_str());
        }
    }

    let caption = if caption_tokens.is_empty() {
        None
    } else {
        Some(caption_tokens.join(" "))
    };

    CodeInfo {
        lang,
        file,
        label,
        caption,
    }
}

fn split_info_tokens(info: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut current = String::new();
    let mut in_quotes = false;

    for c in info.chars() {
        if c == '"' {
            in_quotes = !in_quotes;
            current.push(c);
        } else if c.is_whitespace() && !in_quotes {
            if !current.is_empty() {
                tokens.push(current.clone());
                current.clear();
            }
        } else {
            current.push(c);
        }
    }

    if !current.is_empty() {
        tokens.push(current);
    }

    tokens
}

fn raw_file_value(tok: &str) -> Option<&str> {
    tok.strip_prefix("file=")
        .or_else(|| tok.strip_prefix("include="))
        .or_else(|| tok.strip_prefix("src="))
}

fn unquote(s: &str) -> String {
    let t = s.trim();
    if t.len() >= 2 && t.starts_with('"') && t.ends_with('"') {
        t[1..t.len() - 1].to_string()
    } else {
        t.to_string()
    }
}

fn language_from_path(path: &Path) -> String {
    let ext = path
        .extension()
        .and_then(|s| s.to_str())
        .map(|s| s.to_lowercase())
        .unwrap_or_default();

    match ext.as_str() {
        "c" | "h" => "c".into(),
        "cpp" | "c++" | "cxx" | "cc" | "hpp" | "hxx" | "h++" => "cpp".into(),
        "rs" => "rust".into(),
        "py" | "pyi" => "python".into(),
        "java" => "java".into(),
        "js" | "mjs" | "cjs" => "javascript".into(),
        "ts" | "tsx" => "typescript".into(),
        "html" | "htm" => "html".into(),
        "xml" | "svg" => "xml".into(),
        "bash" | "sh" | "shell" | "zsh" => "bash".into(),
        "sql" => "sql".into(),
        "php" => "php".into(),
        "rb" => "ruby".into(),
        "pl" => "perl".into(),
        "r" => "r".into(),
        "m" => "matlab".into(),
        "go" => "go".into(),
        "puml" | "plantuml" => "plantuml".into(),
        _ => String::new(),
    }
}

fn emit_listing(
    literal: &str,
    lang: &str,
    label: Option<&str>,
    caption: Option<&str>,
    out: &mut String,
    cfg: &Config,
) {
    if !cfg.code.enabled {
        if label.is_some() || caption.is_some() {
            log::warn("code block has label/caption but code rendering is disabled");
        }
        out.push_str(&format!(
            "\\begin{{verbatim}}\n{}\n\\end{{verbatim}}\n",
            literal
        ));
        return;
    }

    if cfg.code.engine.eq_ignore_ascii_case("minted") {
        let m = map_minted_lang(lang);
        let mut opts: Vec<String> = Vec::new();

        if let Some(c) = caption {
            opts.push(format!("caption={{{}}}", format_caption(c)));
        }
        if let Some(l) = label {
            opts.push(format!("label={{{}}}", l));
        }

        if opts.is_empty() {
            out.push_str(&format!(
                "\\begin{{minted}}{{{}}}\n{}\n\\end{{minted}}\n",
                m, literal
            ));
        } else {
            out.push_str(&format!(
                "\\begin{{minted}}[{}]{{{}}}\n{}\n\\end{{minted}}\n",
                opts.join(", "),
                m,
                literal
            ));
        }
    } else {
        let l = map_listings_lang(lang);
        let mut opts: Vec<String> = Vec::new();

        if !l.is_empty() {
            opts.push(format!("language={}", l));
        }
        if let Some(c) = caption {
            opts.push(format!("caption={{{}}}", format_caption(c)));
        }
        if let Some(lbl) = label {
            opts.push(format!("label={{{}}}", lbl));
        }

        if opts.is_empty() {
            out.push_str(&format!("\\begin{{lstlisting}}\n{}\n\\end{{lstlisting}}\n", literal));
        } else {
            out.push_str(&format!(
                "\\begin{{lstlisting}}[{}]\n{}\n\\end{{lstlisting}}\n",
                opts.join(", "),
                literal
            ));
        }
    }
}

fn map_listings_lang(lang: &str) -> String {
    match lang.to_lowercase().as_str() {
        "c" => "C".into(),
        "cpp" | "c++" | "cxx" | "cc" | "hpp" | "hxx" => "C++".into(),
        "rust" | "rs" => "Rust".into(),
        "python" | "py" => "Python".into(),
        "java" => "Java".into(),
        "js" | "javascript" => "JavaScript".into(),
        "ts" | "typescript" => "JavaScript".into(),
        "html" | "htm" => "HTML".into(),
        "xml" => "XML".into(),
        "bash" | "sh" | "shell" | "zsh" => "bash".into(),
        "sql" => "SQL".into(),
        "php" => "PHP".into(),
        "ruby" | "rb" => "Ruby".into(),
        "perl" => "Perl".into(),
        "r" => "R".into(),
        "matlab" => "Matlab".into(),
        "go" | "golang" => "Go".into(),
        "plantuml" | "puml" => "PlantUML".into(),
        _ => String::new(),
    }
}

fn map_minted_lang(lang: &str) -> String {
    match lang.to_lowercase().as_str() {
        "" => "text".into(),
        "c++" | "cxx" | "cc" => "cpp".into(),
        "rs" => "rust".into(),
        "py" => "python".into(),
        "js" => "javascript".into(),
        "ts" => "typescript".into(),
        "sh" | "shell" => "bash".into(),
        "yml" | "yaml" => "yaml".into(),
        "htm" | "html" => "html".into(),
        "plantuml" | "puml" => "text".into(),
        other => other.into(),
    }
}