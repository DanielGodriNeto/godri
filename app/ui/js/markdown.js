(() => {
  const T = (window.T = window.T || {});
  const MAX_BYTES = 200 * 1024;

  function safeUrl(raw) {
    try {
      const u = new URL(raw.trim());
      if (u.protocol === "https:" || u.protocol === "http:") return u.href;
    } catch (_) {}
    return null;
  }

  function makeLink(label, href) {
    const a = document.createElement("a");
    a.textContent = label;
    a.href = href;
    a.rel = "noopener noreferrer";
    a.addEventListener("click", (e) => {
      e.preventDefault();
      if (T.ipc && typeof T.ipc.send === "function") {
        T.ipc.send("open_url", { url: href });
      }
    });
    return a;
  }

  function appendInline(parent, text) {
    // Tokenize inline code, images, links, bold, italic without innerHTML.
    const re = /(`[^`]+`|!\[([^\]]*)\]\(([^)]+)\)|\[([^\]]+)\]\(([^)]+)\)|\*\*([^*]+)\*\*|\*([^*]+)\*)/g;
    let last = 0;
    let m;
    while ((m = re.exec(text)) !== null) {
      if (m.index > last) {
        parent.appendChild(document.createTextNode(text.slice(last, m.index)));
      }
      if (m[1].startsWith("`")) {
        const code = document.createElement("code");
        code.textContent = m[1].slice(1, -1);
        parent.appendChild(code);
      } else if (m[1].startsWith("![")) {
        const alt = m[2] || "imagem";
        const href = safeUrl(m[3]);
        if (href) {
          parent.appendChild(makeLink(alt, href));
        } else {
          parent.appendChild(document.createTextNode(alt));
        }
      } else if (m[1].startsWith("[")) {
        const href = safeUrl(m[5]);
        if (href) {
          parent.appendChild(makeLink(m[4], href));
        } else {
          parent.appendChild(document.createTextNode(m[4]));
        }
      } else if (m[6] !== undefined) {
        const strong = document.createElement("strong");
        strong.textContent = m[6];
        parent.appendChild(strong);
      } else if (m[7] !== undefined) {
        const em = document.createElement("em");
        em.textContent = m[7];
        parent.appendChild(em);
      }
      last = re.lastIndex;
    }
    if (last < text.length) {
      parent.appendChild(document.createTextNode(text.slice(last)));
    }
  }

  function render(input) {
    const frag = document.createDocumentFragment();
    if (!input) return frag;
    const text = String(input).slice(0, MAX_BYTES);
    const lines = text.replace(/\r\n?/g, "\n").split("\n");
    let i = 0;
    while (i < lines.length) {
      const line = lines[i];
      if (!line.trim()) {
        i++;
        continue;
      }
      if (line.startsWith("```")) {
        const buf = [];
        i++;
        while (i < lines.length && !lines[i].startsWith("```")) {
          buf.push(lines[i]);
          i++;
        }
        if (i < lines.length) i++;
        const pre = document.createElement("pre");
        const code = document.createElement("code");
        code.textContent = buf.join("\n");
        pre.appendChild(code);
        frag.appendChild(pre);
        continue;
      }
      const hm = /^(#{1,6})\s+(.*)$/.exec(line);
      if (hm) {
        const h = document.createElement("h" + hm[1].length);
        appendInline(h, hm[2]);
        frag.appendChild(h);
        i++;
        continue;
      }
      if (line.startsWith("> ") || line === ">") {
        const bq = document.createElement("blockquote");
        const buf = [];
        while (i < lines.length && (lines[i].startsWith("> ") || lines[i] === ">")) {
          buf.push(lines[i].slice(2));
          i++;
        }
        appendInline(bq, buf.join("\n"));
        frag.appendChild(bq);
        continue;
      }
      if (/^[-*]\s+/.test(line) || /^\d+\.\s+/.test(line)) {
        const ordered = /^\d+\.\s+/.test(line);
        const list = document.createElement(ordered ? "ol" : "ul");
        const pat = ordered ? /^\d+\.\s+(.*)$/ : /^[-*]\s+(.*)$/;
        while (i < lines.length) {
          const lm = pat.exec(lines[i]);
          if (!lm) break;
          const li = document.createElement("li");
          appendInline(li, lm[1]);
          list.appendChild(li);
          i++;
        }
        frag.appendChild(list);
        continue;
      }
      const p = document.createElement("p");
      const pbuf = [line];
      i++;
      while (
        i < lines.length &&
        lines[i].trim() &&
        !lines[i].startsWith("```") &&
        !/^#{1,6}\s+/.test(lines[i]) &&
        !lines[i].startsWith("> ") &&
        !/^[-*]\s+/.test(lines[i]) &&
        !/^\d+\.\s+/.test(lines[i])
      ) {
        pbuf.push(lines[i]);
        i++;
      }
      appendInline(p, pbuf.join(" "));
      frag.appendChild(p);
    }
    return frag;
  }

  T.markdown = { render };
})();
