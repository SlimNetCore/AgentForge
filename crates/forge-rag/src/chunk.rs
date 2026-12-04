//! Découpage sémantique : AST (tree-sitter) pour le code, sections pour Markdown,
//! fenêtres de lignes pour le reste. Chaque chunk garde ses numéros de ligne (citations).

use tree_sitter::{Language, Node, Parser};

/// Taille cible d'un chunk, en octets/caractères.
const MAX_CHARS: usize = 1500;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Chunk {
    /// 1-indexées, bornes incluses.
    pub start_line: usize,
    pub end_line: usize,
    pub content: String,
}

pub fn chunk_document(path: &str, content: &str) -> Vec<Chunk> {
    let ext = path.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default();
    let language: Option<Language> = match ext.as_str() {
        "rs" => Some(tree_sitter_rust::LANGUAGE.into()),
        "py" => Some(tree_sitter_python::LANGUAGE.into()),
        "js" | "jsx" | "mjs" | "cjs" => Some(tree_sitter_javascript::LANGUAGE.into()),
        "ts" => Some(tree_sitter_typescript::LANGUAGE_TYPESCRIPT.into()),
        "tsx" => Some(tree_sitter_typescript::LANGUAGE_TSX.into()),
        _ => None,
    };
    let mut chunks = match (language, ext.as_str()) {
        (Some(lang), _) => chunk_code(content, &lang).unwrap_or_else(|| chunk_lines(content)),
        (None, "md" | "markdown" | "mdx") => chunk_markdown(content),
        _ => chunk_lines(content),
    };
    chunks.retain(|c| !c.content.trim().is_empty());
    chunks
}

/// Regroupe des lignes consécutives en fenêtres de `MAX_CHARS` ; une ligne géante est découpée.
fn window(lines: &[&str], first_line: usize) -> Vec<Chunk> {
    let mut out = Vec::new();
    let mut cur: Vec<&str> = Vec::new();
    let (mut cur_len, mut cur_start) = (0, first_line);
    let flush = |cur: &mut Vec<&str>, cur_len: &mut usize, start: usize, out: &mut Vec<Chunk>| {
        if !cur.is_empty() {
            out.push(Chunk { start_line: start, end_line: start + cur.len() - 1, content: cur.join("\n") });
            cur.clear();
            *cur_len = 0;
        }
    };
    for (i, line) in lines.iter().enumerate() {
        let n = first_line + i;
        if line.len() > MAX_CHARS {
            flush(&mut cur, &mut cur_len, cur_start, &mut out);
            let chars: Vec<char> = line.chars().collect();
            for piece in chars.chunks(MAX_CHARS) {
                out.push(Chunk { start_line: n, end_line: n, content: piece.iter().collect() });
            }
            cur_start = n + 1;
            continue;
        }
        if !cur.is_empty() && cur_len + line.len() + 1 > MAX_CHARS {
            flush(&mut cur, &mut cur_len, cur_start, &mut out);
            cur_start = n;
        }
        if cur.is_empty() {
            cur_start = n;
        }
        cur.push(line);
        cur_len += line.len() + 1;
    }
    flush(&mut cur, &mut cur_len, cur_start, &mut out);
    out
}

pub fn chunk_lines(content: &str) -> Vec<Chunk> {
    let lines: Vec<&str> = content.lines().collect();
    window(&lines, 1)
}

/// Une section par titre Markdown (hors blocs de code), redécoupée si trop longue.
pub fn chunk_markdown(content: &str) -> Vec<Chunk> {
    let lines: Vec<&str> = content.lines().collect();
    let mut starts = vec![0];
    let mut in_fence = false;
    for (i, line) in lines.iter().enumerate() {
        let t = line.trim_start();
        if t.starts_with("```") || t.starts_with("~~~") {
            in_fence = !in_fence;
        } else if !in_fence && i > 0 && t.starts_with('#') && t.trim_start_matches('#').starts_with(' ') {
            starts.push(i);
        }
    }
    starts.push(lines.len());
    starts.windows(2).flat_map(|w| window(&lines[w[0]..w[1]], w[0] + 1)).collect()
}

/// Découpage par AST : on descend dans les nœuds trop gros (ex. `impl` -> méthodes) puis on
/// regroupe les petites unités contiguës jusqu'à `MAX_CHARS`.
fn chunk_code(src: &str, language: &Language) -> Option<Vec<Chunk>> {
    let mut parser = Parser::new();
    parser.set_language(language).ok()?;
    let tree = parser.parse(src, None)?;

    let mut units = Vec::new();
    collect_units(tree.root_node(), &mut units);
    if units.is_empty() {
        return None;
    }

    let line_starts: Vec<usize> =
        std::iter::once(0).chain(src.match_indices('\n').map(|(i, _)| i + 1)).collect();
    let line_of = |byte: usize| line_starts.partition_point(|&s| s <= byte);

    let mut ranges: Vec<(usize, usize)> = Vec::new();
    for (s, e) in units {
        match ranges.last_mut() {
            Some((cs, ce)) if e - *cs <= MAX_CHARS => *ce = e,
            _ => ranges.push((s, e)),
        }
    }

    let mut out = Vec::new();
    for (s, e) in ranges {
        let text = src.get(s..e)?;
        let (start_line, end_line) = (line_of(s), line_of(e.saturating_sub(1)).max(line_of(s)));
        if text.len() > 2 * MAX_CHARS {
            // Unité atomique géante (ex. littéral énorme) : fenêtres de lignes.
            let lines: Vec<&str> = text.lines().collect();
            out.extend(window(&lines, start_line));
        } else {
            out.push(Chunk { start_line, end_line, content: text.to_owned() });
        }
    }
    Some(out)
}

fn collect_units(node: Node, out: &mut Vec<(usize, usize)>) {
    let len = node.end_byte() - node.start_byte();
    if len <= MAX_CHARS || node.child_count() == 0 {
        out.push((node.start_byte(), node.end_byte()));
        return;
    }
    for i in 0..node.child_count() {
        if let Some(child) = node.child(i) {
            collect_units(child, out);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn markdown_sections_with_line_numbers() {
        let md = "# A\ntexte a\n\n```\n# pas un titre\n```\n## B\ntexte b\n";
        let c = chunk_document("doc.md", md);
        assert_eq!(c.len(), 2);
        assert_eq!((c[0].start_line, c[0].end_line), (1, 6));
        assert_eq!((c[1].start_line, c[1].end_line), (7, 8));
    }

    #[test]
    fn rust_code_is_split_on_ast_boundaries() {
        // Deux grosses fonctions : chacune doit rester entière dans son propre chunk.
        let body = "    let x = 1;\n".repeat(60);
        let src = format!("fn a() {{\n{body}}}\n\nfn b() {{\n{body}}}\n");
        let c = chunk_document("lib.rs", &src);
        assert!(c.len() >= 2);
        assert!(c[0].content.starts_with("fn a()"));
        assert!(c.iter().any(|ch| ch.content.starts_with("fn b()")), "fn b must start a chunk: {c:?}");
        assert_eq!(c[0].start_line, 1);
        assert!(c.iter().all(|ch| ch.end_line >= ch.start_line));
    }

    #[test]
    fn small_items_are_grouped_and_plain_text_windows() {
        let c = chunk_document("a.py", "import os\n\ndef f():\n    return 1\n");
        assert_eq!(c.len(), 1);
        assert_eq!((c[0].start_line, c[0].end_line), (1, 4));
        let long = "mot ".repeat(2000);
        assert!(chunk_document("notes.txt", &long).len() > 1);
        assert!(chunk_document("vide.txt", "  \n").is_empty());
    }
}
