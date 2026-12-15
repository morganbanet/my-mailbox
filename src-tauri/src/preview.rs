//! Turns Word, Excel and PowerPoint attachments into a simple page for the viewer, without
//! any office software: they're zip files of XML. Text, headings, lists, tables, links and
//! pictures come through; exotic layout doesn't, and that's fine for a quick look.

use std::collections::HashMap;
use std::io::{Cursor, Read};

use anyhow::{anyhow, bail, Result};
use base64::Engine as _;
use quick_xml::events::Event;
use quick_xml::Reader;

type Zip = zip::ZipArchive<Cursor<Vec<u8>>>;

pub fn office_to_html(name: &str, bytes: &[u8]) -> Result<String> {
    let ext = name.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
    let mut zip = zip::ZipArchive::new(Cursor::new(bytes.to_vec())).map_err(|_| anyhow!("This file can’t be opened here."))?;
    match ext.as_str() {
        "docx" | "docm" | "dotx" => docx(&mut zip),
        "xlsx" | "xlsm" => xlsx(&mut zip),
        "pptx" | "pptm" => pptx(&mut zip),
        _ => bail!("This kind of file can’t be shown here."),
    }
}

// ------------------------------------------------------------------------------------------
// a tiny XML tree
// ------------------------------------------------------------------------------------------

#[derive(Default, Debug)]
struct Node {
    name: String,
    attrs: Vec<(String, String)>,
    children: Vec<Node>,
    text: String,
}

impl Node {
    fn attr(&self, local: &str) -> Option<&str> {
        self.attrs.iter().find(|(k, _)| k == local).map(|(_, v)| v.as_str())
    }
    fn child(&self, name: &str) -> Option<&Node> {
        self.children.iter().find(|c| c.name == name)
    }
    fn find_all<'a>(&'a self, name: &str, out: &mut Vec<&'a Node>) {
        for c in &self.children {
            if c.name == name {
                out.push(c);
            } else {
                c.find_all(name, out);
            }
        }
    }
    fn first(&self, name: &str) -> Option<&Node> {
        let mut v = Vec::new();
        self.find_all(name, &mut v);
        v.into_iter().next()
    }
    /// All the text inside, in order.
    fn all_text(&self) -> String {
        let mut s = self.text.clone();
        for c in &self.children {
            s.push_str(&c.all_text());
        }
        s
    }
}

fn local(name: &str) -> String {
    name.rsplit(':').next().unwrap_or("").to_string()
}

fn parse(xml: &str) -> Result<Node> {
    let mut reader = Reader::from_str(xml);
    let mut stack: Vec<Node> = vec![Node::default()];
    loop {
        match reader.read_event()? {
            Event::Start(e) => {
                let node = start_node(&e);
                stack.push(node);
            }
            Event::Empty(e) => {
                let node = start_node(&e);
                stack.last_mut().unwrap().children.push(node);
            }
            Event::End(_) => {
                if stack.len() > 1 {
                    let node = stack.pop().unwrap();
                    stack.last_mut().unwrap().children.push(node);
                }
            }
            Event::Text(t) => push_text(&mut stack, &t.xml10_content()),
            Event::CData(t) => push_text(&mut stack, t.as_ref()),
            Event::GeneralRef(r) => {
                let c = match r.resolve_char_ref() {
                    Ok(Some(c)) => Some(c),
                    _ => match &*r {
                        "lt" => Some('<'),
                        "gt" => Some('>'),
                        "amp" => Some('&'),
                        "quot" => Some('"'),
                        "apos" => Some('\''),
                        _ => None,
                    },
                };
                if let Some(c) = c {
                    push_text(&mut stack, &c.to_string());
                }
            }
            Event::Eof => break,
            _ => {}
        }
    }
    while stack.len() > 1 {
        let node = stack.pop().unwrap();
        stack.last_mut().unwrap().children.push(node);
    }
    Ok(stack.pop().unwrap())
}

fn start_node(e: &quick_xml::events::BytesStart) -> Node {
    let attrs = e
        .attributes()
        .flatten()
        .map(|a| (local(a.key.as_ref()), a.value.to_string()))
        .collect();
    Node { name: local(e.name().as_ref()), attrs, ..Default::default() }
}

/// Text goes into a child of its own so it keeps its place among the elements.
fn push_text(stack: &mut [Node], text: &str) {
    let parent = stack.last_mut().unwrap();
    parent.children.push(Node { name: "#text".into(), text: text.to_string(), ..Default::default() });
}

fn read(zip: &mut Zip, path: &str) -> Option<String> {
    let mut f = zip.by_name(path).ok()?;
    let mut s = String::new();
    f.read_to_string(&mut s).ok()?;
    Some(s)
}

fn read_bytes(zip: &mut Zip, path: &str) -> Option<Vec<u8>> {
    let mut f = zip.by_name(path).ok()?;
    let mut v = Vec::new();
    f.read_to_end(&mut v).ok()?;
    Some(v)
}

/// Relationship ids → targets, resolved against the folder of the part they belong to.
fn rels(zip: &mut Zip, rels_path: &str, base: &str) -> HashMap<String, (String, bool)> {
    let mut out = HashMap::new();
    let Some(xml) = read(zip, rels_path) else { return out };
    let Ok(tree) = parse(&xml) else { return out };
    let mut all = Vec::new();
    tree.find_all("Relationship", &mut all);
    for r in all {
        let (Some(id), Some(target)) = (r.attr("Id"), r.attr("Target")) else { continue };
        let external = r.attr("TargetMode") == Some("External");
        let path = if external { target.to_string() } else { resolve(base, target) };
        out.insert(id.to_string(), (path, external));
    }
    out
}

fn resolve(base: &str, target: &str) -> String {
    if let Some(t) = target.strip_prefix('/') {
        return t.to_string();
    }
    let mut parts: Vec<&str> = base.split('/').filter(|p| !p.is_empty()).collect();
    for seg in target.split('/') {
        match seg {
            ".." => {
                parts.pop();
            }
            "." | "" => {}
            s => parts.push(s),
        }
    }
    parts.join("/")
}

fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

fn image_data_url(zip: &mut Zip, path: &str) -> Option<String> {
    let bytes = read_bytes(zip, path)?;
    let ext = path.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
    let mime = match ext.as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "bmp" => "image/bmp",
        "webp" => "image/webp",
        "svg" => "image/svg+xml",
        _ => return None, // emf/wmf etc. can't be shown in a browser
    };
    Some(format!("data:{mime};base64,{}", base64::engine::general_purpose::STANDARD.encode(bytes)))
}

// ------------------------------------------------------------------------------------------
// Word
// ------------------------------------------------------------------------------------------

struct Doc<'z> {
    zip: &'z mut Zip,
    rels: HashMap<String, (String, bool)>,
    out: String,
    in_list: bool,
}

fn docx(zip: &mut Zip) -> Result<String> {
    let xml = read(zip, "word/document.xml").ok_or_else(|| anyhow!("This Word file has no document in it."))?;
    let tree = parse(&xml)?;
    let rels = rels(zip, "word/_rels/document.xml.rels", "word");
    let body = tree.first("body").ok_or_else(|| anyhow!("This Word file is empty."))?;
    let mut doc = Doc { zip, rels, out: String::new(), in_list: false };
    doc.block_children(body);
    doc.close_list();
    Ok(format!("<article class=\"doc\">{}</article>", doc.out))
}

impl Doc<'_> {
    fn close_list(&mut self) {
        if self.in_list {
            self.out.push_str("</ul>");
            self.in_list = false;
        }
    }

    fn block_children(&mut self, node: &Node) {
        for c in &node.children {
            match c.name.as_str() {
                "p" => self.paragraph(c),
                "tbl" => {
                    self.close_list();
                    self.table(c);
                }
                "sectPr" | "#text" => {}
                _ => self.block_children(c), // sdt, customXml, ins…
            }
        }
    }

    fn paragraph(&mut self, p: &Node) {
        let ppr = p.child("pPr");
        let style = ppr.and_then(|x| x.child("pStyle")).and_then(|s| s.attr("val")).unwrap_or("").to_ascii_lowercase();
        let listed = ppr.is_some_and(|x| x.child("numPr").is_some()) || style.contains("list");
        let align = ppr.and_then(|x| x.child("jc")).and_then(|j| j.attr("val")).unwrap_or("");
        let mut inner = String::new();
        self.inline(p, &mut inner);
        let tag = if style == "title" {
            "h1"
        } else if let Some(n) = style.strip_prefix("heading").and_then(|n| n.trim().parse::<u8>().ok()) {
            ["h1", "h2", "h3", "h4", "h5", "h6"][(n.clamp(1, 6) - 1) as usize]
        } else if style == "subtitle" {
            "h2"
        } else {
            "p"
        };
        let css = match align {
            "center" => " style=\"text-align:center\"",
            "right" | "end" => " style=\"text-align:right\"",
            "both" => " style=\"text-align:justify\"",
            _ => "",
        };
        if listed {
            if !self.in_list {
                self.out.push_str("<ul>");
                self.in_list = true;
            }
            self.out.push_str(&format!("<li{css}>{inner}</li>"));
        } else {
            self.close_list();
            if inner.trim().is_empty() {
                self.out.push_str("<p class=\"gap\">&nbsp;</p>");
            } else {
                self.out.push_str(&format!("<{tag}{css}>{inner}</{tag}>"));
            }
        }
    }

    fn inline(&mut self, node: &Node, out: &mut String) {
        for c in &node.children {
            match c.name.as_str() {
                "r" => self.run(c, out),
                "hyperlink" => {
                    let href = c.attr("id").and_then(|id| self.rels.get(id)).filter(|(_, ext)| *ext).map(|(t, _)| t.clone());
                    let mut inner = String::new();
                    self.inline(c, &mut inner);
                    match href.filter(|h| h.starts_with("http") || h.starts_with("mailto:")) {
                        Some(h) => out.push_str(&format!("<a href=\"{}\">{inner}</a>", esc(&h))),
                        None => out.push_str(&inner),
                    }
                }
                "del" | "pPr" | "#text" | "rPr" | "bookmarkStart" | "bookmarkEnd" => {}
                _ => self.inline(c, out), // ins, smartTag, sdtContent, fldSimple…
            }
        }
    }

    fn run(&mut self, r: &Node, out: &mut String) {
        let rpr = r.child("rPr");
        let on = |name: &str| rpr.and_then(|x| x.child(name)).is_some_and(|n| !matches!(n.attr("val"), Some("0" | "false" | "none")));
        let (b, i, u, s) = (on("b"), on("i"), on("u"), on("strike"));
        let mut text = String::new();
        for c in &r.children {
            match c.name.as_str() {
                "t" => text.push_str(&esc(&c.all_text())),
                "tab" => text.push_str("&emsp;"),
                "br" | "cr" => text.push_str("<br>"),
                "drawing" | "pict" => {
                    let mut blips = Vec::new();
                    c.find_all("blip", &mut blips);
                    let mut ids: Vec<String> = blips.iter().filter_map(|b| b.attr("embed").map(str::to_string)).collect();
                    let mut imgs = Vec::new();
                    c.find_all("imagedata", &mut imgs);
                    ids.extend(imgs.iter().filter_map(|b| b.attr("id").map(str::to_string)));
                    for id in ids {
                        if let Some((path, false)) = self.rels.get(&id).cloned() {
                            if let Some(url) = image_data_url(self.zip, &path) {
                                text.push_str(&format!("<img src=\"{url}\" alt=\"\">"));
                            }
                        }
                    }
                }
                _ => {}
            }
        }
        if text.is_empty() {
            return;
        }
        let mut t = text;
        if s {
            t = format!("<s>{t}</s>");
        }
        if u {
            t = format!("<u>{t}</u>");
        }
        if i {
            t = format!("<em>{t}</em>");
        }
        if b {
            t = format!("<strong>{t}</strong>");
        }
        out.push_str(&t);
    }

    fn table(&mut self, tbl: &Node) {
        self.out.push_str("<table>");
        for tr in tbl.children.iter().filter(|c| c.name == "tr") {
            self.out.push_str("<tr>");
            for tc in tr.children.iter().filter(|c| c.name == "tc") {
                let span = tc.child("tcPr").and_then(|p| p.child("gridSpan")).and_then(|g| g.attr("val")).unwrap_or("1");
                self.out.push_str(&format!("<td colspan=\"{}\">", esc(span)));
                let saved = std::mem::take(&mut self.out);
                let was_list = std::mem::replace(&mut self.in_list, false);
                self.block_children(tc);
                self.close_list();
                let cell = std::mem::replace(&mut self.out, saved);
                self.in_list = was_list;
                self.out.push_str(&cell);
                self.out.push_str("</td>");
            }
            self.out.push_str("</tr>");
        }
        self.out.push_str("</table>");
    }
}

// ------------------------------------------------------------------------------------------
// Excel
// ------------------------------------------------------------------------------------------

const MAX_ROWS: usize = 1000;
const MAX_COLS: usize = 60;

fn col_index(cell_ref: &str) -> Option<usize> {
    let mut n = 0usize;
    let mut any = false;
    for ch in cell_ref.chars() {
        if ch.is_ascii_alphabetic() {
            n = n * 26 + (ch.to_ascii_uppercase() as usize - 'A' as usize + 1);
            any = true;
        } else {
            break;
        }
    }
    any.then(|| n - 1)
}

fn col_name(mut i: usize) -> String {
    let mut s = String::new();
    loop {
        s.insert(0, (b'A' + (i % 26) as u8) as char);
        if i < 26 {
            break;
        }
        i = i / 26 - 1;
    }
    s
}

fn xlsx(zip: &mut Zip) -> Result<String> {
    let shared: Vec<String> = read(zip, "xl/sharedStrings.xml")
        .and_then(|x| parse(&x).ok())
        .map(|t| t.children.iter().flat_map(|root| root.children.iter()).filter(|c| c.name == "si").map(Node::all_text).collect())
        .unwrap_or_default();
    let workbook = parse(&read(zip, "xl/workbook.xml").ok_or_else(|| anyhow!("This spreadsheet is empty."))?)?;
    let rels = rels(zip, "xl/_rels/workbook.xml.rels", "xl");
    let mut sheets = Vec::new();
    workbook.find_all("sheet", &mut sheets);
    let mut out = String::from("<article class=\"sheets\">");
    for sheet in sheets {
        let name = sheet.attr("name").unwrap_or("Sheet");
        let Some((path, _)) = sheet.attr("id").and_then(|id| rels.get(id)).cloned() else { continue };
        let Some(xml) = read(zip, &path) else { continue };
        let tree = parse(&xml)?;
        let mut rows = Vec::new();
        tree.find_all("row", &mut rows);
        let mut grid: Vec<Vec<String>> = Vec::new();
        let mut width = 0;
        for row in rows.iter().take(MAX_ROWS) {
            let mut line: Vec<String> = Vec::new();
            for (k, c) in row.children.iter().filter(|c| c.name == "c").enumerate() {
                let col = c.attr("r").and_then(col_index).unwrap_or(k);
                if col >= MAX_COLS {
                    continue;
                }
                let v = c.child("v").map(Node::all_text).unwrap_or_default();
                let value = match c.attr("t") {
                    Some("s") => v.parse::<usize>().ok().and_then(|i| shared.get(i).cloned()).unwrap_or_default(),
                    Some("inlineStr") => c.child("is").map(Node::all_text).unwrap_or_default(),
                    Some("b") => if v == "1" { "TRUE".into() } else { "FALSE".into() },
                    _ => v,
                };
                if line.len() <= col {
                    line.resize(col + 1, String::new());
                }
                line[col] = value;
            }
            width = width.max(line.len());
            grid.push(line);
        }
        while grid.last().is_some_and(|l| l.iter().all(String::is_empty)) {
            grid.pop();
        }
        out.push_str(&format!("<h2>{}</h2>", esc(name)));
        if grid.is_empty() {
            out.push_str("<p class=\"empty\">(empty)</p>");
            continue;
        }
        out.push_str("<div class=\"grid-wrap\"><table class=\"grid\"><thead><tr><th></th>");
        for i in 0..width {
            out.push_str(&format!("<th>{}</th>", col_name(i)));
        }
        out.push_str("</tr></thead><tbody>");
        for (r, line) in grid.iter().enumerate() {
            out.push_str(&format!("<tr><th>{}</th>", r + 1));
            for i in 0..width {
                let v = line.get(i).map(String::as_str).unwrap_or("");
                let num = !v.is_empty() && v.parse::<f64>().is_ok();
                out.push_str(&format!("<td{}>{}</td>", if num { " class=\"n\"" } else { "" }, esc(v)));
            }
            out.push_str("</tr>");
        }
        out.push_str("</tbody></table></div>");
        if rows.len() > MAX_ROWS {
            out.push_str(&format!("<p class=\"empty\">Showing the first {MAX_ROWS} rows.</p>"));
        }
    }
    out.push_str("</article>");
    Ok(out)
}

// ------------------------------------------------------------------------------------------
// PowerPoint
// ------------------------------------------------------------------------------------------

fn pptx(zip: &mut Zip) -> Result<String> {
    let mut slides: Vec<(u32, String)> = zip
        .file_names()
        .filter_map(|n| {
            let n = n.ok()?;
            let num = n.strip_prefix("ppt/slides/slide")?.strip_suffix(".xml")?.parse().ok()?;
            Some((num, n.to_string()))
        })
        .collect();
    slides.sort();
    if slides.is_empty() {
        bail!("This presentation has no slides.");
    }
    let mut out = String::from("<article class=\"slides\">");
    for (num, path) in slides {
        let Some(xml) = read(zip, &path) else { continue };
        let tree = parse(&xml)?;
        let rels = rels(zip, &format!("ppt/slides/_rels/slide{num}.xml.rels"), "ppt/slides");
        out.push_str(&format!("<section class=\"slide\"><span class=\"slide-no\">{num}</span>"));
        // Shapes in order: text boxes become paragraphs (the first one as the title), pictures stay pictures.
        let mut first = true;
        let mut shapes = Vec::new();
        collect_shapes(&tree, &mut shapes);
        for shape in shapes {
            if shape.name == "pic" {
                if let Some((p, false)) = shape.first("blip").and_then(|b| b.attr("embed")).and_then(|id| rels.get(id)).cloned() {
                    if let Some(url) = image_data_url(zip, &p) {
                        out.push_str(&format!("<img src=\"{url}\" alt=\"\">"));
                    }
                }
                continue;
            }
            let mut paras = Vec::new();
            shape.find_all("p", &mut paras);
            let lines: Vec<String> = paras.iter().map(|p| p.all_text()).filter(|t| !t.trim().is_empty()).collect();
            if lines.is_empty() {
                continue;
            }
            if first {
                out.push_str(&format!("<h2>{}</h2>", esc(&lines[0])));
                for l in &lines[1..] {
                    out.push_str(&format!("<p>{}</p>", esc(l)));
                }
                first = false;
            } else if lines.len() > 1 {
                out.push_str("<ul>");
                for l in &lines {
                    out.push_str(&format!("<li>{}</li>", esc(l)));
                }
                out.push_str("</ul>");
            } else {
                out.push_str(&format!("<p>{}</p>", esc(&lines[0])));
            }
        }
        out.push_str("</section>");
    }
    out.push_str("</article>");
    Ok(out)
}

fn collect_shapes<'a>(node: &'a Node, out: &mut Vec<&'a Node>) {
    for c in &node.children {
        match c.name.as_str() {
            "sp" | "pic" => out.push(c),
            _ => collect_shapes(c, out),
        }
    }
}
