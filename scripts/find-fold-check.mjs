// Checks the find.rs folding and counting scripts in Node, with no dependency.
// Run: node scripts/find-fold-check.mjs [path/to/find.rs]
import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
const findRs = process.argv[2] ?? fileURLToPath(new URL("../app/src/find.rs", import.meta.url));
const src = readFileSync(findRs, "utf8");
const grab = (name) => {
  const m = src.match(new RegExp(`const ${name}: &str = r#"([\\s\\S]*?)"#;`));
  if (!m) throw new Error("missing " + name);
  return m[1];
};
const fold = src.match(/const FOLD_JS: &str = r#"([\s\S]*?)"#;/)[1];
const CHROME = grab("CHROME_FIND").replace("FOLD", fold);
const SERVO = grab("SERVO_FIND").replace("FOLD", fold);

// Minimal DOM: element and text nodes, splitText, insertBefore, TreeWalker over text.
class Node_ {
  constructor(nodeName, parent) { this.nodeName = nodeName; this.parentNode = parent ?? null; this.children = []; this.style = { cssText: "" }; this.isConnected = true; }
  get textContent() { return this.nodeValue !== undefined ? this.nodeValue : this.children.map(c => c.textContent).join(""); }
  appendChild(c) { if (c.parentNode) c.parentNode.remove(c); c.parentNode = this; this.children.push(c); return c; }
  insertBefore(n, ref) { if (n.parentNode) n.parentNode.remove(n); n.parentNode = this; const i = this.children.indexOf(ref); this.children.splice(i < 0 ? this.children.length : i, 0, n); return n; }
  remove(c) { this.children = this.children.filter(x => x !== c); c.parentNode = null; c.isConnected = false; }
  replaceChild(n, old) { this.insertBefore(n, old); this.remove(old); return old; }
  normalize() {
    for (let i = 0; i < this.children.length; i++) {
      const c = this.children[i];
      if (c.nodeValue !== undefined) {
        if (c.nodeValue === "") { this.remove(c); i--; continue; }
        while (this.children[i + 1]?.nodeValue !== undefined) { c.nodeValue += this.children[i + 1].nodeValue; this.remove(this.children[i + 1]); }
      } else c.normalize();
    }
  }
  splitText(off) {
    const rest = new Node_(undefined, this.parentNode); rest.nodeValue = this.nodeValue.slice(off);
    this.nodeValue = this.nodeValue.slice(0, off);
    const sib = this.parentNode.children; sib.splice(sib.indexOf(this) + 1, 0, rest); return rest;
  }
  scrollIntoView() {}
}
function text(v) { const t = new Node_("#text", null); t.nodeValue = v; return t; }
function buildBody(parts) {
  const body = new Node_("BODY", null);
  for (const p of parts) {
    if (p.el) { const e = new Node_(p.el, body); e.appendChild(text(p.t)); body.appendChild(e); }
    else body.appendChild(text(p));
  }
  return body;
}
function run(parts, q, back = false, clear = false) {
  const body = buildBody(parts);
  global.document = {
    body,
    documentElement: body,
    createElement: (n) => new Node_(n.toUpperCase(), null),
    createTextNode: (t) => text(t),
    createTreeWalker: () => {
      const out = []; const walk = (n) => { for (const c of n.children) { if (c.nodeValue !== undefined) out.push(c); else walk(c); } };
      walk(body);
      let i = 0; return { nextNode: () => (i < out.length ? out[i++] : null) };
    },
  };
  global.NodeFilter = { SHOW_TEXT: 4 };
  globalThis.window = globalThis; delete globalThis.__godriFind;
  const js = SERVO;
  const r = eval(js + `(${JSON.stringify(q)},${back},${clear})`);
  const html = (n) => n.nodeValue !== undefined ? n.nodeValue : `[${n.children.map(html).join("")}]`;
  return { answer: JSON.parse(r), marks: globalThis.__godriFind.marks.map(m => m.textContent), body: html(body) };
}
function chromeCount(bodyText, q) {
  global.window = { getSelection: () => ({ removeAllRanges() {} }), find: () => true };
  global.document = { body: { innerText: bodyText } };
  return eval(CHROME + `(${JSON.stringify(q)},false,false)`);
}

const cases = [];
const check = (name, got, want) => cases.push([name, JSON.stringify(got) === JSON.stringify(want), got, want]);

// Servo: acento e maiuscula nos dois sentidos
check("servo acao finds acao-ação", run(["quatro ação e acao"], "acao").answer.n, 2);
check("servo ação finds ação-acao", run(["quatro ação e acao"], "ação").answer.n, 2);
check("servo ACAO upper", run(["Ação, AÇÃO, acao"], "acao").answer.n, 3);
check("servo decomposed query", run(["ação ação"], "ac\u0327a\u0303o").answer.n, 2);
check("servo decomposed text", run(["ac\u0327a\u0303o acao"], "ação").answer.n, 2);
check("servo ç folds to c", run(["cerca Cerca"], "çerca").answer.n, 2);
const emoji = run(["😀😀 ação acao"], "acao");
check("servo emoji before word count", emoji.answer.n, 2);
check("servo emoji highlight text", emoji.marks, ["ação", "acao"]);
check("servo highlight keeps original text", run(["Ação x"], "ACAO").marks, ["Ação"]);
check("servo empty fold query does not hang", run(["abc"], "\u0301").answer.n, 0);
check("servo no match", run(["abc"], "xyz").answer.n, 0);
const split = run([{ el: "b", t: "ação" }, " acao"], "acao");
check("servo across element count", split.answer.n, 2);
check("servo marks keep text", split.body.includes("ação") && split.body.includes("acao"), true);
check("servo step wraps", (() => { const r = run(["ação acao ação"], "acao"); return r.answer.n; })(), 3);

// Chromium: contagem sem acento
check("chromium count acao vs ação", chromeCount("ação acao Ação", "acao"), { n: 3, ok: true });
check("chromium count ação vs acao", chromeCount("ação acao Ação", "ação"), { n: 3, ok: true });
check("chromium combining-only query", chromeCount("abc", "\u0301"), { n: 0, ok: false });
check("chromium emoji before", chromeCount("😀 ação", "acao"), { n: 1, ok: true });

let bad = 0;
for (const [name, ok, got, want] of cases) {
  if (!ok) bad++;
  console.log(`${ok ? "PASS" : "FAIL"} ${name}${ok ? "" : ` got=${JSON.stringify(got)} want=${JSON.stringify(want)}`}`);
}
console.log(`${cases.length - bad}/${cases.length} passed`);
process.exit(bad ? 1 : 0);
