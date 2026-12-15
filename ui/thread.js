// Splits a reply into the new letter and the earlier letters it quotes, so a conversation
// reads as a stack of separate sheets instead of one long page of nested quotes.
// Works on Gmail, Outlook, Apple Mail, Thunderbird and Yahoo styles, and on plain text.
//
// Everything here runs on inert documents from DOMParser: nothing in a letter executes.

const MAX_DEPTH = 30;

/** Returns [{ html?, text?, from?, date?, to?, subject? }, …], newest first. */
export function splitThread(letter) {
  try {
    if (letter.html) {
      const { parts, styles } = splitHtmlDoc(letter.html);
      return parts.map((p) => ({ ...p, html: styles + p.html }));
    }
    return splitText(letter.text || '');
  } catch (e) {
    window.uiLog?.(`thread split failed: ${e?.message || e}`);
    return [letter.html ? { html: sanitizeHtml(letter.html) } : { text: letter.text || '' }];
  }
}

// ------------------------------------------------------------------------------------------
// HTML
// ------------------------------------------------------------------------------------------

/** Removes everything in an email's HTML that could act rather than show. */
function sanitize(doc) {
  doc.querySelectorAll('script, noscript, meta[http-equiv], base, link, iframe, frame, frameset, object, embed, applet, form, input, button, textarea, select, portal').forEach((el) => el.remove());
  doc.querySelectorAll('*').forEach((el) => {
    for (const attr of [...el.attributes]) {
      const name = attr.name.toLowerCase();
      const value = attr.value.trim().toLowerCase();
      if (name.startsWith('on') || name === 'formaction' || name === 'srcdoc') el.removeAttribute(attr.name);
      else if (['href', 'src', 'xlink:href', 'action', 'background', 'poster'].includes(name)
        && /^(javascript|vbscript|data:text\/html|file):/.test(value.replace(/\s+/g, ''))) el.removeAttribute(attr.name);
    }
  });
  return doc;
}

export function sanitizeHtml(html) {
  const doc = sanitize(new DOMParser().parseFromString(html, 'text/html'));
  const styles = [...doc.querySelectorAll('style')].map((s) => s.outerHTML).join('');
  return styles + doc.body.innerHTML;
}

function splitHtmlDoc(html) {
  const doc = sanitize(new DOMParser().parseFromString(html, 'text/html'));
  const styles = [...doc.querySelectorAll('style')].map((s) => { const o = s.outerHTML; s.remove(); return o; }).join('');
  const parts = [];
  let body = doc.body;
  let pending = {};
  for (let depth = 0; depth < MAX_DEPTH; depth++) {
    const boundary = findBoundary(body);
    if (!boundary) break;
    const range = doc.createRange();
    range.setStartBefore(boundary.node);
    range.setEndAfter(body.lastChild);
    const quoted = doc.createElement('div');
    quoted.append(range.extractContents());
    parts.push({ ...pending, html: body.innerHTML });
    pending = takeHeader(quoted, boundary);
    unwrapQuote(quoted);
    body = quoted;
  }
  parts.push({ ...pending, html: body.innerHTML });
  // Drop empty sheets (a forward with no note of its own, say) but keep their headers.
  const out = [];
  let carry = null;
  for (const p of parts) {
    if (!htmlHasContent(p.html) && out.length && p !== parts[0]) {
      if (p.from) carry = p; // keep its header for the letter that follows
      continue;
    }
    out.push(carry && !p.from ? { ...carry, ...p, from: carry.from, date: carry.date, subject: carry.subject } : p);
    carry = null;
  }
  return { parts: out, styles };
}

const BOUNDARY_SELECTORS = [
  '.gmail_quote_container', '.gmail_quote', 'blockquote[type="cite"]', '#divRplyFwdMsg', '#appendonsend',
  '.yahoo_quoted', '#mail-editor-reference-message-container', '.moz-cite-prefix', '.moz-forward-container',
  '.protonmail_quote', '.zmail_extra', '#reply-intro', 'div[data-marker="__QUOTED_TEXT__"]',
].join(',');

const ATTRIBUTION = /^\s*(On\b[\s\S]{4,300}?\bwrote:|Le\b[\s\S]{4,300}?a écrit\s*:|Am\b[\s\S]{4,300}?schrieb\b[\s\S]{0,80}:|El\b[\s\S]{4,300}?escribió:)/i;
const SEPARATOR = /^\s*-{2,}\s*(Original Message|Forwarded message|Mensaje original|Message d'origine|Ursprüngliche Nachricht)\s*-{2,}/i;
const FROM_LINE = /^\s*(From|De|Von|Van)\s*:/i;
const HEADER_LINE = /^\s*(Sent|Date|To|Subject|Envoyé|Gesendet|Enviado|Betreff|Objet|Asunto)\s*:/i;

function findBoundary(root) {
  const candidates = [];
  const el = root.querySelector(BOUNDARY_SELECTORS);
  if (el) {
    // Outlook puts a rule just before its header block.
    let node = el;
    const prev = el.previousElementSibling;
    if (prev && prev.tagName === 'HR') node = prev;
    candidates.push({ node, kind: 'element', el });
  }
  // Text markers: "On … wrote:", "-----Original Message-----", or a From:/Sent: block.
  const walker = root.ownerDocument.createTreeWalker(root, NodeFilter.SHOW_TEXT);
  const texts = [];
  for (let n = walker.nextNode(); n; n = walker.nextNode()) if (n.nodeValue.trim()) texts.push(n);
  for (let i = 0; i < texts.length; i++) {
    const t = texts[i].nodeValue;
    // The attribution is often split over a few text nodes (a link around the address).
    const joined = texts.slice(i, i + 6).map((x) => x.nodeValue).join(' ').replace(/\s+/g, ' ');
    if (/^\s*(On|Le|Am|El)\b/i.test(t) && ATTRIBUTION.test(joined)) { candidates.push({ node: texts[i], kind: 'attribution' }); break; }
    if (SEPARATOR.test(t)) { candidates.push({ node: texts[i], kind: 'separator' }); break; }
    if (FROM_LINE.test(t)) {
      const near = texts.slice(i, i + 12).map((x) => x.nodeValue).join('\n');
      if (HEADER_LINE.test(near.split(/\n/).slice(1).join('\n')) || /\n\s*(Sent|Date)\s*:/i.test(near)) {
        let node = texts[i];
        const block = node.parentElement?.closest('p, div, td, span');
        const hr = block?.previousElementSibling;
        if (hr && hr.tagName === 'HR') node = hr;
        candidates.push({ node, kind: 'headers' });
        break;
      }
    }
  }
  if (!candidates.length) return null;
  candidates.sort((a, b) => (a.node === b.node ? 0 : a.node.compareDocumentPosition(b.node) & Node.DOCUMENT_POSITION_FOLLOWING ? -1 : 1));
  const first = candidates[0];
  // Don't split off the whole letter (a quote at the very top usually isn't a reply chain).
  if (!hasContentBefore(root, first.node) && first.kind !== 'element') {
    const others = candidates.slice(1);
    return others[0] || null;
  }
  return first;
}

function hasContentBefore(root, node) {
  const range = root.ownerDocument.createRange();
  range.setStart(root, 0);
  range.setEndBefore(node);
  const frag = range.cloneContents();
  return (frag.textContent || '').trim().length > 0 || !!frag.querySelector?.('img');
}

function hasContent(el) {
  return (el.textContent || '').trim().length > 0 || !!el.querySelector('img');
}

function htmlHasContent(html) {
  const d = document.createElement('div');
  d.innerHTML = html;
  return hasContent(d);
}

/** Text of an element with line breaks where blocks and <br>s are. */
function linesOf(el) {
  const clone = el.cloneNode(true);
  clone.querySelectorAll('br').forEach((br) => br.replaceWith('\n'));
  clone.querySelectorAll('p, div, tr, li, h1, h2, h3, h4, h5, h6, blockquote, hr').forEach((b) => b.append('\n'));
  return (clone.textContent || '').replace(/ /g, ' ').split('\n').map((l) => l.trim());
}

function parseAttribution(line) {
  const m = /^(?:On|Le|Am|El)\s+([\s\S]+?)\s*[<(\[]?\s*(?:mailto:)?([^\s<>()[\]@]+@[^\s<>()[\]]+?)\s*[>)\]]?\s*(?:wrote|a écrit|schrieb|escribió)/i.exec(line);
  if (!m) return {};
  const pre = m[1].replace(/["<(\[\s]+$/g, '').trim();
  // "Mon, Dec 7, 2026 at 12:13 PM Juniper Hale": the name follows the time.
  const time = /\d{1,2}[:.]\d{2}(?:\s*[AaPp]\.?[Mm]\.?)?/g;
  let cut = -1;
  for (let t; (t = time.exec(pre));) cut = t.index + t[0].length;
  let date = pre, name = '';
  if (cut > 0) {
    date = pre.slice(0, cut);
    name = pre.slice(cut).replace(/^[\s,]+/, '');
  } else {
    const comma = pre.lastIndexOf(',');
    if (comma > 0) { date = pre.slice(0, comma); name = pre.slice(comma + 1).trim(); }
  }
  return { from: { name: name.replace(/^"|[",]+$/g, '').trim(), address: m[2] }, date: date.replace(/,\s*$/, '') };
}

function parseHeaderLines(lines) {
  const meta = {};
  const grab = (re) => { const l = lines.find((x) => re.test(x)); return l ? l.replace(re, '').trim() : ''; };
  const from = grab(/^\s*(From|De|Von|Van)\s*:\s*/i);
  if (from) {
    const m = /^(.*?)\s*[<[(]\s*(?:mailto:)?([^\s<>[\]()]+@[^\s<>[\]()]+)\s*[>\])]/.exec(from);
    meta.from = m ? { name: m[1].replace(/"/g, '').trim(), address: m[2] } : (from.includes('@') ? { name: '', address: from } : { name: from, address: '' });
  }
  const date = grab(/^\s*(Sent|Date|Envoyé|Gesendet|Enviado|Datum)\s*:\s*/i);
  if (date) meta.date = date;
  const to = grab(/^\s*(To|À|An|Para|Aan)\s*:\s*/i);
  if (to) meta.to = to;
  const subject = grab(/^\s*(Subject|Objet|Betreff|Asunto|Onderwerp)\s*:\s*/i);
  if (subject) meta.subject = subject;
  return meta;
}

/** Reads who/when from the start of a quoted part, and removes those header lines from it. */
function takeHeader(quoted, boundary) {
  const doc = quoted.ownerDocument;
  const lines = linesOf(quoted).filter(Boolean).slice(0, 14);
  let meta = {};
  const joined = lines.slice(0, 6).join(' ');
  if (ATTRIBUTION.test(joined)) meta = parseAttribution(joined);
  else meta = parseHeaderLines(lines.slice(SEPARATOR.test(lines[0] || '') ? 1 : 0));

  // Remove the attribution / header block: everything up to the end of the line that finishes it.
  const walker = doc.createTreeWalker(quoted, NodeFilter.SHOW_TEXT);
  let endNode = null;
  let seen = '';
  let headerish = 0;
  for (let n = walker.nextNode(); n; n = walker.nextNode()) {
    const v = n.nodeValue;
    if (!v.trim()) continue;
    seen += ` ${v}`;
    if (ATTRIBUTION.test(seen.replace(/\s+/g, ' '))) { endNode = n; break; }
    if (SEPARATOR.test(v) || FROM_LINE.test(v) || HEADER_LINE.test(v)) { headerish++; endNode = n; continue; }
    // the value after a bold label ("<b>Subject:</b> Hello")
    if (headerish && endNode && /:\s*$/.test(endNode.nodeValue)) { endNode = n; continue; }
    if (headerish) break;
    if (seen.length > 600) break;
  }
  if (endNode) {
    const range = doc.createRange();
    range.setStart(quoted, 0);
    const block = endNode.parentElement?.closest('p, div, td, font, span');
    // If the header sits in its own small block, take the block; otherwise stop at the line.
    if (block && block !== quoted && quoted.contains(block) && (block.textContent || '').length < 700) range.setEndAfter(block);
    else range.setEndAfter(endNode);
    range.deleteContents();
    // Outlook's empty header containers and the rule above them
    for (let i = 0; i < 6; i++) {
      const first = [...quoted.childNodes].find((n) => !(n.nodeType === 3 && !n.nodeValue.trim()));
      if (first?.nodeType === 1 && (first.matches('hr, #appendonsend, #divRplyFwdMsg, .gmail_attr, .moz-cite-prefix') && !hasContent(first) || first.nodeName === 'BR')) first.remove();
      else break;
    }
    // and the line break that followed it
    while (quoted.firstChild && ((quoted.firstChild.nodeType === 3 && !quoted.firstChild.nodeValue.trim()) || quoted.firstChild.nodeName === 'BR')) quoted.firstChild.remove();
  }
  if (boundary.kind === 'element' && !meta.from && boundary.el?.matches?.('blockquote')) meta = {};
  return meta;
}

/** A quoted letter usually sits inside a <blockquote> (or a Gmail quote div): take it out. */
function unwrapQuote(quoted) {
  for (let i = 0; i < 4; i++) {
    const kids = [...quoted.childNodes].filter((n) => !(n.nodeType === 3 && !n.nodeValue.trim()) && n.nodeName !== 'BR');
    if (kids.length !== 1 || kids[0].nodeType !== 1) return;
    const only = kids[0];
    if (!/^(BLOCKQUOTE|DIV)$/.test(only.nodeName)) return;
    if (only.nodeName === 'DIV' && !only.matches(BOUNDARY_SELECTORS) && !only.className) return;
    only.replaceWith(...only.childNodes);
  }
}

// ------------------------------------------------------------------------------------------
// Plain text
// ------------------------------------------------------------------------------------------

function splitText(text) {
  const parts = [];
  let lines = text.replace(/\r\n/g, '\n').split('\n');
  let meta = {};
  for (let depth = 0; depth < MAX_DEPTH; depth++) {
    const at = findTextBoundary(lines);
    if (at < 0) break;
    parts.push({ ...meta, text: lines.slice(0, at.index).join('\n').trimEnd() });
    let rest = lines.slice(at.index);
    let headerLen = 0;
    if (at.kind === 'attribution') {
      const joined = rest.slice(0, 3).join(' ');
      meta = parseAttribution(joined);
      headerLen = rest.slice(0, 3).findIndex((l) => /(wrote|a écrit|schrieb|escribió)\b.*:\s*$/i.test(l)) + 1 || 1;
    } else {
      let i = SEPARATOR.test(rest[0]) ? 1 : 0;
      const start = i;
      while (i < rest.length && i < start + 10 && (FROM_LINE.test(rest[i]) || HEADER_LINE.test(rest[i]) || /^\s*(Cc)\s*:/i.test(rest[i]))) i++;
      meta = parseHeaderLines(rest.slice(start, i));
      headerLen = i;
    }
    rest = rest.slice(headerLen);
    // One level of "> " comes off.
    const quotedLines = rest.filter((l) => l.trim());
    if (quotedLines.length && quotedLines.filter((l) => /^\s*>/.test(l)).length / quotedLines.length > 0.6) {
      rest = rest.map((l) => l.replace(/^\s*> ?/, ''));
    }
    while (rest.length && !rest[0].trim()) rest.shift();
    lines = rest;
  }
  parts.push({ ...meta, text: lines.join('\n').trimEnd() });
  return parts.filter((p, i) => i === 0 || p.text.trim() || p.from);
}

function findTextBoundary(lines) {
  for (let i = 1; i < lines.length; i++) {
    const l = lines[i];
    const joined = lines.slice(i, i + 3).join(' ');
    if (/^\s*(On|Le|Am|El)\b/i.test(l) && ATTRIBUTION.test(joined)) return { index: i, kind: 'attribution' };
    if (SEPARATOR.test(l)) return { index: i, kind: 'separator' };
    if (FROM_LINE.test(l) && lines.slice(i + 1, i + 6).some((x) => HEADER_LINE.test(x))) return { index: i, kind: 'headers' };
  }
  return -1;
}
