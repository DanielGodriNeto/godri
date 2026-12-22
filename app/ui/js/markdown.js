/* Safe markdown renderer: string -> DocumentFragment.
   Never builds HTML: every node is createElement/createTextNode/textContent, no innerHTML/eval.
   Raw HTML is just text. Images become alt text + http(s) link. Links open in a new tab through
   the `open_url` command and never navigate the UI. Input is capped at 200 KiB. */
(function (T) {
  "use strict";
  const MAX_BYTES = 200 * 1024;
  const MAX_DEPTH = 12;

  const isWeb = (u) => typeof u === "string" && /^https?:\/\//i.test(u) && !/[\s\u0000-\u001f]/.test(u);
  const isWord = (ch) => !!ch && /[A-Za-z0-9\u00c0-\u024f]/.test(ch);
  function el(tag, cls) { const e = document.createElement(tag); if (cls) e.className = cls; return e; }
  function txt(s) { return document.createTextNode(s); }

  function openUrl(url) {
    if (!isWeb(url)) return;
    if (T.ipc && typeof T.ipc.send === "function") T.ipc.send("open_url", { url });
    else if (T.actions && typeof T.actions.navigate === "function") T.actions.navigate(url, true);
  }

  function linkEl(url, label, depth) {
    const a = el("a", "md-link");
    a.setAttribute("href", url);
    a.setAttribute("rel", "noopener noreferrer");
    a.setAttribute("target", "_blank");
    a.addEventListener("click", (e) => { e.preventDefault(); openUrl(url); });
    a.addEventListener("auxclick", (e) => { if (e.button === 1) { e.preventDefault(); openUrl(url); } });
    if (label) inline(a, label, depth + 1);
    else a.appendChild(txt(url));
    return a;
  }

  /* Finds the closing `]` of a link label and the closing `)` of its destination.
     Scans are bounded so a hostile input cannot turn the parser quadratic. */
  function parseLinkAt(s, open) {
    let depth = 0, endLabel = -1;
    const labelLimit = Math.min(s.length, open + 2000);
    for (let i = open; i < labelLimit; i++) {
      const ch = s[i];
      if (ch === "\\") { i++; continue; }
      if (ch === "[") depth++;
      else if (ch === "]") { depth--; if (depth === 0) { endLabel = i; break; } }
    }
    if (endLabel < 0 || s[endLabel + 1] !== "(") return null;
    let pdepth = 0, endUrl = -1;
    const urlLimit = Math.min(s.length, endLabel + 2 + 4096);
    for (let j = endLabel + 1; j < urlLimit; j++) {
      const ch = s[j];
      if (ch === "\\") { j++; continue; }
      if (ch === "(") pdepth++;
      else if (ch === ")") { pdepth--; if (pdepth === 0) { endUrl = j; break; } }
    }
    if (endUrl < 0) return null;
    let url = s.slice(endLabel + 2, endUrl).trim();
    if (url.length > 1 && url[0] === "<" && url[url.length - 1] === ">") url = url.slice(1, -1).trim();
    return { label: s.slice(open + 1, endLabel), url, end: endUrl + 1 };
  }

  function image(parent, alt, url, depth) {
    if (isWeb(url)) {
      if (alt && alt !== url) { parent.appendChild(txt(alt)); parent.appendChild(txt(" ")); parent.appendChild(linkEl(url, url, depth)); }
      else parent.appendChild(linkEl(url, alt || url, depth));
    } else {
      if (alt) parent.appendChild(txt(alt));
      if (url) { if (alt) parent.appendChild(txt(" ")); parent.appendChild(txt(url)); }
    }
  }

  function findClose(s, from, marker, underscore) {
    let pos = from;
    while (pos <= s.length - marker.length) {
      const idx = s.indexOf(marker, pos);
      if (idx < 0) return -1;
      if (!underscore) return idx;
      if (!isWord(s[idx + marker.length])) return idx;
      pos = idx + 1;
    }
    return -1;
  }

  function inline(parent, s, depth) {
    if (depth > MAX_DEPTH) { parent.appendChild(txt(s)); return; }
    const len = s.length;
    let i = 0, start = 0;
    const flush = (end) => { if (end > start) parent.appendChild(txt(s.slice(start, end))); };
    while (i < len) {
      const c = s[i];
      if (c === "\\" && i + 1 < len && /[\\`*_{}\[\]()#+\-.!>]/.test(s[i + 1])) {
        flush(i); parent.appendChild(txt(s[i + 1])); i += 2; start = i; continue;
      }
      if (c === "`") {
        const end = s.indexOf("`", i + 1);
        if (end > i) {
          flush(i);
          const code = el("code", "md-code");
          code.textContent = s.slice(i + 1, end);
          parent.appendChild(code);
          i = end + 1; start = i; continue;
        }
      }
      if (c === "!" && s[i + 1] === "[") {
        const m = parseLinkAt(s, i + 1);
        if (m) {
          flush(i);
          image(parent, m.label, m.url, depth);
          i = m.end; start = i; continue;
        }
      }
      if (c === "[") {
        const m = parseLinkAt(s, i);
        if (m) {
          flush(i);
          if (isWeb(m.url)) parent.appendChild(linkEl(m.url, m.label || m.url, depth));
          else parent.appendChild(txt(s.slice(i, m.end)));
          i = m.end; start = i; continue;
        }
      }
      if (c === "*" || c === "_") {
        const underscore = c === "_";
        if (underscore && i > 0 && isWord(s[i - 1])) { i++; continue; }
        const dbl = s[i + 1] === c;
        const marker = dbl ? c + c : c;
        const end = findClose(s, i + marker.length, marker, underscore);
        if (end >= 0) {
          flush(i);
          const node = el(dbl ? "strong" : "em");
          inline(node, s.slice(i + marker.length, end), depth + 1);
          parent.appendChild(node);
          i = end + marker.length; start = i; continue;
        }
      }
      i++;
    }
    flush(len);
  }

  function listMatch(line) {
    const m = /^([ \t]*)([-*+]|\d{1,9}[.)])[ \t]+(.*)$/.exec(line);
    if (!m) return null;
    return { indent: m[1].length, ordered: /\d/.test(m[2]), text: m[3] };
  }

  const indentOf = (line) => (/^[ \t]*/.exec(line) || [""])[0].length;

  function isBlockStart(line) {
    return /^ {0,3}(`{3,}|~{3,})/.test(line) || /^ {0,3}#{1,6}(?:[ \t]|$)/.test(line) || /^ {0,3}>/.test(line) || !!listMatch(line);
  }

  function parseList(parent, lines, i, indent, depth) {
    const first = listMatch(lines[i]);
    const list = el(first.ordered ? "ol" : "ul", "md-list");
    while (i < lines.length && depth < MAX_DEPTH) {
      const cur = listMatch(lines[i]);
      if (!cur || cur.indent !== indent || cur.ordered !== first.ordered) break;
      const li = el("li", "md-li");
      const parts = [cur.text];
      i++;
      while (i < lines.length) {
        const l = lines[i];
        if (!l.trim()) {
          let j = i + 1;
          while (j < lines.length && !lines[j].trim()) j++;
          if (j < lines.length) {
            const nm = listMatch(lines[j]);
            const nextIndent = nm ? nm.indent : indentOf(lines[j]);
            if ((nm || /^[ \t]+/.test(lines[j])) && nextIndent > indent) { i = j; continue; }
          }
          break;
        }
        const nm = listMatch(l);
        if (nm) break;
        if (/^[ \t]+/.test(l) && indentOf(l) > indent) { parts.push(l.trim()); i++; continue; }
        break;
      }
      inline(li, parts.join("\n"), depth + 1);
      if (i < lines.length) {
        const nm = listMatch(lines[i]);
        if (nm && nm.indent > indent && depth + 1 < MAX_DEPTH) i = parseList(li, lines, i, nm.indent, depth + 1);
      }
      list.appendChild(li);
    }
    parent.appendChild(list);
    return i;
  }

  function blocks(parent, text, depth) {
    const lines = text.split("\n");
    let i = 0;
    while (i < lines.length) {
      const line = lines[i];
      if (!line.trim()) { i++; continue; }

      const fm = /^ {0,3}(`{3,}|~{3,})(.*)$/.exec(line);
      if (fm) {
        const fence = fm[1][0];
        const min = fm[1].length;
        const closeRe = fence === "`" ? /^ {0,3}(`{3,})[ \t]*$/ : /^ {0,3}(~{3,})[ \t]*$/;
        const codeLines = [];
        i++;
        while (i < lines.length) {
          const cm = closeRe.exec(lines[i]);
          if (cm && cm[1].length >= min) { i++; break; }
          codeLines.push(lines[i]);
          i++;
        }
        const pre = el("pre", "md-pre");
        const code = el("code", "md-code-block");
        code.textContent = codeLines.join("\n");
        pre.appendChild(code);
        parent.appendChild(pre);
        continue;
      }

      const hm = /^ {0,3}(#{1,6})(?:[ \t]+(.*?))?[ \t]*$/.exec(line);
      if (hm) {
        const h = el("h" + hm[1].length, "md-h");
        inline(h, (hm[2] || "").replace(/[ \t]+#+$/, ""), depth + 1);
        parent.appendChild(h);
        i++;
        continue;
      }

      if (/^ {0,3}>/.test(line)) {
        if (depth < MAX_DEPTH) {
          const qLines = [];
          while (i < lines.length && /^ {0,3}>/.test(lines[i])) {
            qLines.push(lines[i].replace(/^ {0,3}> ?/, ""));
            i++;
          }
          const bq = el("blockquote", "md-quote");
          blocks(bq, qLines.join("\n"), depth + 1);
          parent.appendChild(bq);
          continue;
        }
      }

      const lm = listMatch(line);
      if (lm && depth < MAX_DEPTH) {
        i = parseList(parent, lines, i, lm.indent, depth);
        continue;
      }

      const plines = [line];
      i++;
      while (i < lines.length && lines[i].trim() && !isBlockStart(lines[i])) { plines.push(lines[i]); i++; }
      const p = el("p", "as-p md-p");
      inline(p, plines.join("\n"), depth + 1);
      parent.appendChild(p);
    }
  }

  function render(input) {
    const src = input == null ? "" : String(input);
    const cut = src.length > MAX_BYTES ? src.slice(0, MAX_BYTES) : src;
    const frag = document.createDocumentFragment();
    blocks(frag, cut.replace(/\r\n?/g, "\n"), 0);
    return frag;
  }

  render.render = render;
  T.markdown = render;
})((window.T = window.T || {}));
