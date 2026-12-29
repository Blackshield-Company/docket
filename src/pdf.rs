//! Minimal text PDF. Courier is a standard font, so this stays offline
//! and adds no crate. Court summaries are short; this is not a typesetter.

const PAGE_W: f32 = 612.0;
const PAGE_H: f32 = 792.0;
const MARGIN: f32 = 54.0;
const FONT_SIZE: f32 = 10.0;
const LEADING: f32 = 13.0;
const WRAP_AT: usize = 84;

pub fn render_pdf(text: &str) -> Vec<u8> {
    let lines = wrap_lines(text);
    let capacity = ((PAGE_H - MARGIN * 2.0) / LEADING) as usize;
    let capacity = capacity.max(1);
    let mut pages: Vec<Vec<String>> = Vec::new();
    for chunk in lines.chunks(capacity) {
        pages.push(chunk.to_vec());
    }
    if pages.is_empty() {
        pages.push(Vec::new());
    }

    let mut body = Vec::new();
    body.extend_from_slice(b"%PDF-1.4\n");
    let mut offsets = vec![0];

    let page_count = pages.len();
    let font_id = 3;
    let first_page_id = 4;

    write_obj(
        &mut body,
        &mut offsets,
        1,
        b"<< /Type /Catalog /Pages 2 0 R >>",
    );

    let mut kids = String::from("<< /Type /Pages /Kids [");
    for i in 0..page_count {
        let id = first_page_id + i * 2;
        kids.push_str(&format!(" {id} 0 R"));
    }
    kids.push_str(&format!(" ] /Count {page_count} >>"));
    write_obj(&mut body, &mut offsets, 2, kids.as_bytes());
    write_obj(
        &mut body,
        &mut offsets,
        font_id,
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Courier >>",
    );

    for (i, page_lines) in pages.iter().enumerate() {
        let page_id = first_page_id + i * 2;
        let content_id = page_id + 1;
        let page = format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {PAGE_W} {PAGE_H}] /Contents {content_id} 0 R /Resources << /Font << /F1 {font_id} 0 R >> >> >>"
        );
        write_obj(&mut body, &mut offsets, page_id, page.as_bytes());

        let stream = page_stream(page_lines);
        let content = format!(
            "<< /Length {} >>\nstream\n{}\nendstream",
            stream.len(),
            stream
        );
        write_obj(&mut body, &mut offsets, content_id, content.as_bytes());
    }

    let xref_at = body.len();
    let size = offsets.len();
    body.extend_from_slice(format!("xref\n0 {size}\n").as_bytes());
    body.extend_from_slice(b"0000000000 65535 f \n");
    for offset in offsets.iter().skip(1) {
        body.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
    }
    body.extend_from_slice(
        format!("trailer\n<< /Size {size} /Root 1 0 R >>\nstartxref\n{xref_at}\n%%EOF\n")
            .as_bytes(),
    );
    body
}

fn write_obj(body: &mut Vec<u8>, offsets: &mut Vec<usize>, id: usize, inner: &[u8]) {
    offsets.push(body.len());
    body.extend_from_slice(format!("{id} 0 obj\n").as_bytes());
    body.extend_from_slice(inner);
    body.extend_from_slice(b"\nendobj\n");
}

fn page_stream(lines: &[String]) -> String {
    let mut out = format!(
        "BT\n/F1 {FONT_SIZE} Tf\n{MARGIN} {} Td\n{LEADING} TL\n",
        PAGE_H - MARGIN
    );
    for line in lines {
        out.push('(');
        out.push_str(&pdf_escape(line));
        out.push_str(") Tj T*\n");
    }
    out.push_str("ET");
    out
}

fn wrap_lines(text: &str) -> Vec<String> {
    let mut lines = Vec::new();
    for raw in text.lines() {
        let ascii = to_pdf_text(raw);
        if ascii.is_empty() {
            lines.push(String::new());
            continue;
        }
        let mut rest = ascii.as_str();
        while rest.len() > WRAP_AT {
            let mut cut = WRAP_AT;
            if let Some(space) = rest[..WRAP_AT].rfind(' ') {
                if space > 20 {
                    cut = space;
                }
            }
            lines.push(rest[..cut].trim_end().to_string());
            rest = rest[cut..].trim_start();
        }
        lines.push(rest.to_string());
    }
    lines
}

fn to_pdf_text(raw: &str) -> String {
    raw.chars()
        .map(|ch| match ch {
            '\u{2014}' | '\u{2013}' => '-',
            c if c.is_ascii() && !c.is_control() => c,
            _ => '?',
        })
        .collect()
}

fn pdf_escape(s: &str) -> String {
    let mut out = String::new();
    for ch in s.chars() {
        match ch {
            '\\' | '(' | ')' => {
                out.push('\\');
                out.push(ch);
            }
            c => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pdf_contains_case_text_and_a_real_xref() {
        let text = "DOCKET — CR-2026-0142\nDefendant: Client J.D.\nCharges: (possession)\n";
        let pdf = render_pdf(text);
        let raw = String::from_utf8_lossy(&pdf);
        assert!(raw.starts_with("%PDF-1.4\n"));
        assert!(raw.contains("CR-2026-0142"));
        assert!(raw.contains("Client J.D."));
        assert!(raw.contains("\\(possession\\)"));
        assert!(raw.contains("%%EOF"));
        let start = raw.rfind("startxref\n").unwrap();
        let xref_at: usize = raw[start + "startxref\n".len()..]
            .lines()
            .next()
            .unwrap()
            .trim()
            .parse()
            .unwrap();
        assert_eq!(&pdf[xref_at..xref_at + 4], b"xref");
    }

    #[test]
    fn pdf_trailing_newline_does_not_create_blank_page() {
        let lines: Vec<String> = (0..52).map(|i| format!("line {i:02}")).collect();
        let text = format!("{}\n", lines.join("\n"));
        let pdf = render_pdf(&text);
        let raw = String::from_utf8_lossy(&pdf);
        assert!(raw.contains("/Count 1 >>"), "{raw}");
        assert_eq!(raw.matches("/Type /Page /Parent").count(), 1);

        let two_pages = render_pdf(&format!("{text}line 53\n"));
        let raw_two = String::from_utf8_lossy(&two_pages);
        assert!(raw_two.contains("/Count 2 >>"), "{raw_two}");
        assert_eq!(raw_two.matches("/Type /Page /Parent").count(), 2);
    }

    #[test]
    fn pdf_crlf_does_not_emit_question_marks() {
        let pdf = render_pdf("DOCKET\r\nDefendant: Client J.D.\r\n");
        let raw = String::from_utf8_lossy(&pdf);
        assert!(raw.contains("(DOCKET) Tj"), "{raw}");
        assert!(raw.contains("(Defendant: Client J.D.) Tj"), "{raw}");
        assert!(!raw.contains("?"), "{raw}");
    }

    #[test]
    fn pdf_xref_and_stream_lengths_match_byte_offsets() {
        let lines: Vec<String> = (0..120)
            .map(|i| format!("Line {i:03} (case) \\ notes"))
            .collect();
        let text = lines.join("\n");
        let pdf = render_pdf(&text);
        assert!(pdf.iter().all(u8::is_ascii));
        let raw = std::str::from_utf8(&pdf).unwrap();

        let page_count = 120usize.div_ceil(52);
        assert!(page_count > 1);
        assert!(raw.contains(&format!("/Count {page_count} >>")), "{raw}");
        assert_eq!(raw.matches("/Type /Page /Parent 2 0 R").count(), page_count);

        let start = raw.rfind("startxref\n").unwrap();
        let xref_at: usize = raw[start + "startxref\n".len()..]
            .lines()
            .next()
            .unwrap()
            .trim()
            .parse()
            .unwrap();
        assert_eq!(&pdf[xref_at..xref_at + 5], b"xref\n");

        let mut xref_lines = raw[xref_at..].lines();
        assert_eq!(xref_lines.next(), Some("xref"));
        let range_line = xref_lines.next().unwrap();
        let (start_id, size): (usize, usize) = {
            let mut parts = range_line.split_whitespace();
            let first = parts.next().unwrap().parse().unwrap();
            let count = parts.next().unwrap().parse().unwrap();
            (first, count)
        };
        assert_eq!(start_id, 0);
        assert_eq!(size, 3 + 2 * page_count + 1);
        assert_eq!(xref_lines.next(), Some("0000000000 65535 f "));

        let mut offsets = Vec::new();
        for _ in 1..size {
            let entry = xref_lines.next().unwrap();
            assert_eq!(entry.len(), 19, "{entry:?}");
            assert!(entry.ends_with(" 00000 n "), "{entry:?}");
            offsets.push(entry[..10].parse::<usize>().unwrap());
        }

        assert!(raw.contains(&format!("/Size {size} /Root 1 0 R")));
        for (idx, offset) in offsets.iter().enumerate() {
            let id = idx + 1;
            assert!(
                raw[*offset..].starts_with(&format!("{id} 0 obj\n")),
                "object {id} not at xref offset {offset}"
            );
        }

        let pages_obj_offset = offsets[1];
        let pages_obj = &raw[pages_obj_offset..];
        let kids_start = pages_obj.find("/Kids [").unwrap() + "/Kids [".len();
        let kids_end = pages_obj[kids_start..].find(']').unwrap() + kids_start;
        let kids_tokens: Vec<&str> = pages_obj[kids_start..kids_end].split_whitespace().collect();
        let expected_ids: Vec<String> = (0..page_count)
            .flat_map(|i| {
                let page_id = (4 + 2 * i).to_string();
                [page_id, "0".to_string(), "R".to_string()]
            })
            .collect();
        let expected_refs: Vec<&str> = expected_ids.iter().map(String::as_str).collect();
        assert_eq!(kids_tokens, expected_refs);

        for i in 0..page_count {
            let content_id = 5 + 2 * i;
            let offset = offsets[content_id - 1];
            let header_and_rest = &raw[offset..];
            assert!(header_and_rest.contains(&format!("{content_id} 0 obj\n<< /Length ")));
            let len_marker = "/Length ";
            let len_pos = header_and_rest.find(len_marker).unwrap() + len_marker.len();
            let len_end = header_and_rest[len_pos..].find(' ').unwrap() + len_pos;
            let stream_len: usize = header_and_rest[len_pos..len_end].parse().unwrap();

            let stream_tag = "stream\n";
            let stream_start = header_and_rest.find(stream_tag).unwrap() + stream_tag.len();
            let stream_abs_start = offset + stream_start;
            let stream_bytes = &pdf[stream_abs_start..stream_abs_start + stream_len];
            let stream_str = std::str::from_utf8(stream_bytes).unwrap();
            assert!(stream_str.starts_with("BT\n/F1 10 Tf\n54 738 Td\n13 TL\n"));
            assert!(stream_str.ends_with("ET"));
            assert!(
                raw[stream_abs_start + stream_len..].starts_with("\nendstream\nendobj\n"),
                "stream {content_id} length mismatch"
            );

            let first_line_on_page = i * 52;
            let last_line_on_page = ((i + 1) * 52).min(120) - 1;
            assert!(stream_str.contains(&format!(
                "(Line {first_line_on_page:03} \\(case\\) \\\\ notes) Tj T*\n"
            )));
            assert!(stream_str.contains(&format!(
                "(Line {last_line_on_page:03} \\(case\\) \\\\ notes) Tj T*\n"
            )));
            let tj_count = stream_str.matches(") Tj T*\n").count();
            assert_eq!(tj_count, last_line_on_page - first_line_on_page + 1);
        }
    }

    #[test]
    fn wrap_lines_boundaries_words_and_blank_lines() {
        assert_eq!(wrap_lines(&"x".repeat(84)), vec!["x".repeat(84)]);
        assert_eq!(
            wrap_lines(&"x".repeat(85)),
            vec!["x".repeat(84), "x".to_string()]
        );

        let word_wrap = format!("{} {}", "a".repeat(30), "b".repeat(60));
        assert_eq!(wrap_lines(&word_wrap), vec!["a".repeat(30), "b".repeat(60)]);

        let spaced = format!("{}   {}", "a".repeat(30), "b".repeat(60));
        assert_eq!(wrap_lines(&spaced), vec!["a".repeat(30), "b".repeat(60)]);

        let early_space = format!("{} {}", "a".repeat(10), "b".repeat(90));
        assert_eq!(
            wrap_lines(&early_space),
            vec![
                format!("{} {}", "a".repeat(10), "b".repeat(73)),
                "b".repeat(17)
            ]
        );

        assert!(wrap_lines("").is_empty());
        assert_eq!(wrap_lines("alpha\n\nbeta\n"), vec!["alpha", "", "beta"]);
    }

    #[test]
    fn wrap_lines_multibyte_text_is_ascii_and_utf8_safe() {
        let raw = format!("{}{}{}", "é".repeat(40), "日本語", "x".repeat(50));
        let wrapped = wrap_lines(&raw);
        assert_eq!(
            wrapped,
            vec![
                format!("{}{}", "?".repeat(43), "x".repeat(41)),
                "x".repeat(9)
            ]
        );
        for line in &wrapped {
            assert!(line.is_ascii());
            assert!(line.len() <= WRAP_AT);
        }

        let dashes = format!("{}\u{2014}\u{2013}{}", "z".repeat(82), "q".repeat(10));
        let wrapped_dashes = wrap_lines(&dashes);
        assert!(wrapped_dashes
            .iter()
            .all(|l| l.is_ascii() && l.len() <= WRAP_AT));
        assert_eq!(
            wrapped_dashes.join(""),
            format!("{}--{}", "z".repeat(82), "q".repeat(10))
        );
    }

    #[test]
    fn pdf_escapes_delimiters_and_sanitizes_non_ascii() {
        assert_eq!(pdf_escape(r"a\b(c)d\"), r"a\\b\(c\)d\\");
        assert_eq!(pdf_escape(""), "");

        let pdf = render_pdf(r"C:\case\(draft)\file.pdf");
        let raw = std::str::from_utf8(&pdf).unwrap();
        assert!(raw.contains(r"(C:\\case\\\(draft\)\\file.pdf) Tj"), "{raw}");

        assert_eq!(to_pdf_text("a\u{2014}b\u{2013}c\u{00e9}\t"), "a-b-c??");
        assert_eq!(to_pdf_text(""), "");

        let pdf = render_pdf("Café — 山田\u{0007}\nsecond");
        assert!(pdf.iter().all(u8::is_ascii));
        let raw = std::str::from_utf8(&pdf).unwrap();
        assert!(raw.contains("(Caf? - ???) Tj"), "{raw}");
        assert!(raw.contains("(second) Tj"), "{raw}");
    }

    #[test]
    fn render_pdf_empty_input_and_page_stream_layout() {
        let pdf = render_pdf("");
        let raw = std::str::from_utf8(&pdf).unwrap();
        assert!(raw.contains("/Count 1 >>"));
        assert_eq!(raw.matches("/Type /Page /Parent").count(), 1);
        assert!(!raw.contains(" Tj"));
        assert!(raw.ends_with("%%EOF\n"));

        let pdf_blanks = render_pdf("\n\n");
        let raw_blanks = std::str::from_utf8(&pdf_blanks).unwrap();
        assert_eq!(raw_blanks.matches("() Tj T*").count(), 2);

        assert_eq!(page_stream(&[]), "BT\n/F1 10 Tf\n54 738 Td\n13 TL\nET");
        assert_eq!(
            page_stream(&["(x)".to_string(), String::new()]),
            "BT\n/F1 10 Tf\n54 738 Td\n13 TL\n(\\(x\\)) Tj T*\n() Tj T*\nET"
        );
    }
}
