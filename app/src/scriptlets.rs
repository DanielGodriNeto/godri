//! Scriptlets: small page scripts that filter rules of the form `site##+js(name, args)` run
//! in a page (set a property to a fixed value, make a read or write of a property throw,
//! remove an attribute or a class, drop timers). The scripts below are Godri's own; names
//! follow the common filter-list names so ordinary rules find them. The `adblock` crate
//! turns a rule into a call and escapes its arguments as JSON strings; every argument
//! therefore arrives as a string, and each script checks its own input.

use adblock::resources::{MimeType, PermissionMask, Resource, ResourceType};

/// Shared by the property scriptlets: walks `chain` (`a.b.c`) down from `window`, waiting for
/// parts that do not exist yet, and defines the last property with what `descriptor` returns.
/// Only plain names pass, so a rule can never reach `__proto__` or `constructor` by dots.
const TRAP: &str = r#"function godriTrap(chain, descriptor) {
  if (typeof chain !== 'string' || !/^[A-Za-z_$][\w$]*(\.[A-Za-z_$][\w$]*)*$/.test(chain)) return;
  var names = chain.split('.');
  if (names.indexOf('__proto__') >= 0 || names.indexOf('prototype') >= 0 || names.indexOf('constructor') >= 0) return;
  var isObject = function (v) { return v !== null && (typeof v === 'object' || typeof v === 'function'); };
  var walk = function (owner, parts) {
    var prop = parts[0];
    if (parts.length === 1) {
      try { Object.defineProperty(owner, prop, descriptor(owner, prop)); } catch (e) {}
      return;
    }
    var rest = parts.slice(1), current;
    try { current = owner[prop]; } catch (e) { return; }
    if (isObject(current)) { walk(current, rest); return; }
    if (current !== undefined) return;
    var held;
    try {
      Object.defineProperty(owner, prop, {
        configurable: true,
        get: function () { return held; },
        set: function (v) { held = v; if (isObject(v)) walk(v, rest); }
      });
    } catch (e) {}
  };
  walk(window, names);
}"#;

const SET_CONSTANT: &str = r#"function godriSetConstant(chain, raw) {
  var fixed = { 'undefined': undefined, 'false': false, 'true': true, 'null': null, 'emptyString': '', 'emptyArray': [], 'emptyObj': {} };
  var value;
  if (Object.prototype.hasOwnProperty.call(fixed, raw)) value = fixed[raw];
  else if (raw === 'noopFunc') value = function () {};
  else if (raw === 'trueFunc') value = function () { return true; };
  else if (raw === 'falseFunc') value = function () { return false; };
  else if (typeof raw === 'string' && /^-?[0-9]{1,9}$/.test(raw)) value = parseInt(raw, 10);
  else return;
  godriTrap(chain, function () {
    return { configurable: true, get: function () { return value; }, set: function () {} };
  });
}"#;

const ABORT_READ: &str = r#"function godriAbortOnRead(chain) {
  godriTrap(chain, function () {
    return { configurable: true, get: function () { throw new ReferenceError('godri'); }, set: function () {} };
  });
}"#;

const ABORT_WRITE: &str = r#"function godriAbortOnWrite(chain) {
  godriTrap(chain, function (owner, prop) {
    var held = owner[prop];
    return { configurable: true, get: function () { return held; }, set: function () { throw new ReferenceError('godri'); } };
  });
}"#;

/// Runs `change(element, name)` for each name on each match, now and as the page grows (the
/// observer stops after 40 passes, so a page that never settles is left alone).
const WATCH: &str = r#"function godriWatch(names, selector, defaultSelector, change) {
  if (typeof names !== 'string' || names.length > 200 || !/^[A-Za-z_][\w:.-]*(\|[A-Za-z_][\w:.-]*)*$/.test(names)) return;
  var list = names.split('|');
  var query = typeof selector === 'string' && selector.length > 0 && selector.length < 500 ? selector : list.map(defaultSelector).join(',');
  var passes = 0, timer = 0;
  var run = function () {
    timer = 0;
    var found;
    try { found = document.querySelectorAll(query); } catch (e) { return; }
    for (var i = 0; i < found.length; i++) for (var j = 0; j < list.length; j++) change(found[i], list[j]);
  };
  var again = function () {
    if (timer || passes >= 40) return;
    passes++;
    timer = setTimeout(run, 200);
  };
  run();
  var start = function () { run(); new MutationObserver(again).observe(document.documentElement, { childList: true, subtree: true }); };
  if (document.readyState === 'loading') document.addEventListener('DOMContentLoaded', start); else start();
}"#;

const REMOVE_ATTR: &str = r#"function godriRemoveAttr(names, selector) {
  godriWatch(names, selector, function (n) { return '[' + n + ']'; }, function (e, n) { e.removeAttribute(n); });
}"#;

const REMOVE_CLASS: &str = r#"function godriRemoveClass(names, selector) {
  godriWatch(names, selector, function (n) { return '.' + n; }, function (e, n) { e.classList.remove(n); });
}"#;

/// Timers whose callback text contains `needle` (a plain piece of text, no pattern) and, when
/// `delay` is given, that wait exactly that many milliseconds, never run.
const NO_TIMEOUT: &str = r#"function godriNoTimeout(needle, delay) {
  var real = window.setTimeout;
  var wait = typeof delay === 'string' && /^[0-9]{1,9}$/.test(delay) ? parseInt(delay, 10) : -1;
  var text = typeof needle === 'string' ? needle : '';
  window.setTimeout = function (callback, ms) {
    var body = '';
    try { body = String(callback); } catch (e) {}
    if (body.indexOf(text) >= 0 && (wait < 0 || Number(ms) === wait)) return 0;
    return real.apply(this, arguments);
  };
}"#;

/// Turns a rule argument into a test: `/pattern/flags` is a regular expression, anything else
/// is a plain piece of text, and a leading `!` flips the answer. Empty means "no condition"
/// (null); text over 300 characters or a broken pattern never matches, so a bad rule does less
/// rather than more. A list is data from the network, so a pattern that can take exponential
/// time on a crafted input is refused too (see `godriSafePattern`), and a pattern is only
/// tried on the first 20000 characters of its input.
const MATCHER: &str = r#"function godriSafePattern(source) {
  if (source.length > 200) return false;
  if (/\\[1-9k]/.test(source)) return false;
  var group = /\((?:[^()\\]|\\.)*\)[*+{]/g, found;
  while ((found = group.exec(source)) !== null) if (/[*+{|]/.test(found[0].slice(0, -1))) return false;
  return true;
}
function godriMatcher(text) {
  if (typeof text !== 'string' || text === '') return null;
  var never = function () { return false; };
  var negate = text.charAt(0) === '!';
  if (negate) text = text.slice(1);
  if (text.length > 300) return never;
  var test;
  var m = /^\/(.+)\/([gimsu]*)$/.exec(text);
  if (m) {
    if (!godriSafePattern(m[1])) return never;
    try { var re = new RegExp(m[1], m[2].replace('g', '')); test = function (s) { return re.test(s.slice(0, 20000)); }; } catch (e) { return never; }
  } else {
    test = function (s) { return s.indexOf(text) >= 0; };
  }
  return function (s) { return test(String(s)) !== negate; };
}"#;

/// Throws when `chain` is read or written while a script that matches `needle` (its inline text
/// or its address; any script when there is no needle) is running.
const ABORT_CURRENT: &str = r#"function godriAbortCurrentScript(chain, needle) {
  var matches = godriMatcher(needle);
  var own = document.currentScript;
  godriTrap(chain, function (owner, prop) {
    var held = owner[prop];
    var check = function () {
      var now = document.currentScript;
      if (!now || now === own) return;
      if (!matches || matches(now.textContent || '') || (now.src && matches(now.src))) throw new ReferenceError('godri');
    };
    return { configurable: true, get: function () { check(); return held; }, set: function (v) { check(); held = v; } };
  });
}"#;

/// `window.open` calls whose address matches `needle` (any address when empty) do nothing.
const NO_WINDOW_OPEN: &str = r#"function godriNoWindowOpen(needle) {
  var matches = godriMatcher(needle);
  var real = window.open;
  window.open = function (url) {
    if (!matches || matches(url === undefined || url === null ? '' : url)) return null;
    return real.apply(this, arguments);
  };
}"#;

/// Listeners of event type `type` whose function text matches `pattern` (either may be empty
/// for "any") are never added.
const DEFUSE_LISTENER: &str = r#"function godriDefuseListener(type, pattern) {
  var kind = godriMatcher(type), body = godriMatcher(pattern);
  var real = EventTarget.prototype.addEventListener;
  EventTarget.prototype.addEventListener = function (name, handler) {
    var text = '';
    try { text = typeof handler === 'function' ? String(handler) : (handler && typeof handler.handleEvent === 'function' ? String(handler.handleEvent) : ''); } catch (e) {}
    if ((!kind || kind(name)) && (!body || body(text))) return;
    return real.apply(this, arguments);
  };
}"#;

/// Shared by the node text scriptlets: calls `act(node, text)` for every node of the kind
/// `nodeName` (`script`, `style`, any tag name, or `#text`) whose text passes `test`, in the page
/// now and in what the page adds or changes later. A node is changed at most 3 times, so a
/// replacement that matches its own pattern cannot loop.
const NODE_TEXT: &str = r#"function godriNodeText(nodeName, test, act) {
  if (typeof nodeName !== 'string' || (nodeName !== '#text' && !/^[A-Za-z][A-Za-z0-9-]*$/.test(nodeName))) return;
  var wanted = nodeName.toUpperCase();
  var changes = new WeakMap();
  var read = function (node) { return node.nodeType === 3 ? node.nodeValue : node.textContent; };
  var handle = function (node) {
    if (!node || String(node.nodeName).toUpperCase() !== wanted) return;
    var text = read(node);
    if (typeof text !== 'string' || text.length === 0 || text.length > 500000) return;
    var count = changes.get(node) || 0;
    if (count >= 3) return;
    var hit = false;
    try { hit = test(text); } catch (e) {}
    if (!hit) return;
    changes.set(node, count + 1);
    act(node, text);
  };
  var scan = function (root) {
    if (root.nodeType === 3) { handle(root); return; }
    if (root.nodeType !== 1 && root.nodeType !== 9) return;
    if (wanted === '#TEXT') {
      var walker = document.createTreeWalker(root, 4), current;
      while ((current = walker.nextNode())) handle(current);
      return;
    }
    if (root.nodeType === 1) handle(root);
    var found = root.querySelectorAll(nodeName);
    for (var i = 0; i < found.length; i++) handle(found[i]);
  };
  new MutationObserver(function (records) {
    for (var i = 0; i < records.length; i++) {
      var r = records[i];
      handle(r.target);
      for (var j = 0; j < r.addedNodes.length; j++) scan(r.addedNodes[j]);
    }
  }).observe(document, { childList: true, subtree: true, characterData: true });
  scan(document);
}"#;

/// Empties the nodes of kind `nodeName` whose text matches `condition` (text, or `/pattern/`).
/// Without a condition nothing is removed.
const REMOVE_NODE_TEXT: &str = r#"function godriRemoveNodeText(nodeName, condition) {
  var matches = godriMatcher(condition);
  if (!matches) return;
  godriNodeText(nodeName, matches, function (node) {
    if (node.nodeType === 3) node.nodeValue = ''; else node.textContent = '';
  });
}"#;

/// Replaces `pattern` (text, or `/pattern/flags`) with `replacement` in the text of nodes of
/// kind `nodeName`; an optional `condition` (text or `/pattern/`) must match the whole node text
/// first. A pattern that is empty, too long or unsafe changes nothing.
const REPLACE_NODE_TEXT: &str = r#"function godriReplaceNodeText(nodeName, pattern, replacement, condition) {
  if (typeof pattern !== 'string' || pattern === '' || pattern.length > 300) return;
  var to = typeof replacement === 'string' ? replacement : '';
  if (to.length > 2000) return;
  var m = /^\/(.+)\/([gimsu]*)$/.exec(pattern), re = null;
  if (m) {
    if (!godriSafePattern(m[1])) return;
    try { re = new RegExp(m[1], m[2]); } catch (e) { return; }
  }
  var guard = godriMatcher(condition);
  godriNodeText(nodeName, function (text) { return !guard || guard(text); }, function (node, text) {
    var next = re ? text.replace(re, to) : text.split(pattern).join(to);
    if (next === text) return;
    if (node.nodeType === 3) node.nodeValue = next; else node.textContent = next;
  });
}"#;

/// Turns a rule argument into a test on a request (`{ url, method, body }`): words separated
/// by spaces, each `url:text`, `method:text`, `body:text` or a bare word (the address); every
/// word must match (text, or `/pattern/`). Without a word there is no test (null), so a rule
/// with no argument never touches a request.
const REQUEST_TEST: &str = r#"function godriRequestTest(needle) {
  if (typeof needle !== 'string' || needle.length > 600) return null;
  var words = needle.split(/\s+/), tests = [];
  for (var i = 0; i < words.length; i++) {
    var key = /^(url|method|body):(.*)$/.exec(words[i]);
    var test = godriMatcher(key ? key[2] : words[i]);
    if (test) tests.push([key ? key[1] : 'url', test]);
  }
  if (tests.length === 0) return null;
  return function (info) {
    for (var j = 0; j < tests.length; j++) if (!tests[j][1](info[tests[j][0]])) return false;
    return true;
  };
}
function godriRequestInfo(resource, init, bodyOf) {
  var info = { url: '', method: 'GET', body: '' };
  try {
    var isRequest = typeof Request === 'function' && resource instanceof Request;
    info.url = new URL(isRequest ? resource.url : String(resource), location.href).href;
    info.method = String((init && init.method) || (isRequest ? resource.method : 'GET')).toUpperCase();
    var body = bodyOf(init);
    info.body = typeof body === 'string' ? body : (typeof URLSearchParams === 'function' && body instanceof URLSearchParams ? body.toString() : '');
  } catch (e) {}
  return info;
}"#;

/// `fetch` calls that match `needle` (see `godriRequestTest`) never leave the page: the caller
/// gets an empty answer with status 200 (`emptyObj` or `emptyArr` as the second argument give `{}`
/// or `[]` as its body).
const NO_FETCH: &str = r#"function godriNoFetch(needle, answer) {
  var test = godriRequestTest(needle), real = window.fetch;
  if (!test || typeof real !== 'function' || typeof Response !== 'function') return;
  var text = answer === 'emptyObj' ? '{}' : answer === 'emptyArr' ? '[]' : '';
  window.fetch = function (resource, init) {
    var hit = false;
    try { hit = test(godriRequestInfo(resource, init, function (i) { return i && i.body; })); } catch (e) {}
    if (hit) return Promise.resolve(new Response(text, { status: 200, statusText: 'OK' }));
    return real.apply(this, arguments);
  };
}"#;

/// `XMLHttpRequest`s that match `needle` (see `godriRequestTest`) are never sent: the object
/// looks finished (status 200, empty answer) and gets its `readystatechange`, `load` and
/// `loadend` events a moment later.
const NO_XHR: &str = r#"function godriNoXhr(needle) {
  var test = godriRequestTest(needle);
  if (!test || typeof XMLHttpRequest !== 'function') return;
  var proto = XMLHttpRequest.prototype, realOpen = proto.open, realSend = proto.send;
  var calls = new WeakMap();
  var faked = ['readyState', 'status', 'statusText', 'response', 'responseText', 'responseURL'];
  proto.open = function (method, url) {
    for (var i = 0; i < faked.length; i++) delete this[faked[i]];
    try { calls.set(this, { method: String(method).toUpperCase(), url: new URL(String(url), location.href).href }); } catch (e) { calls.delete(this); }
    return realOpen.apply(this, arguments);
  };
  proto.send = function (body) {
    var call = calls.get(this), xhr = this, hit = false;
    try { hit = !!call && test({ url: call.url, method: call.method, body: typeof body === 'string' ? body : '' }); } catch (e) {}
    if (!hit) return realSend.apply(this, arguments);
    var values = [4, 200, 'OK', '', '', call.url];
    for (var i = 0; i < faked.length; i++) Object.defineProperty(xhr, faked[i], { configurable: true, value: values[i] });
    setTimeout(function () {
      ['readystatechange', 'load', 'loadend'].forEach(function (name) { xhr.dispatchEvent(new Event(name)); });
    }, 1);
  };
}"#;

fn resource(name: &str, aliases: &[&str], kind: MimeType, source: &str, dependencies: &[&str]) -> Resource {
    let mut content = String::new();
    crate::capture::push_base64(&mut content, source.as_bytes());
    Resource {
        name: name.to_string(),
        aliases: aliases.iter().map(|a| (*a).to_string()).collect(),
        kind: ResourceType::Mime(kind),
        content,
        dependencies: dependencies.iter().map(|d| (*d).to_string()).collect(),
        permission: PermissionMask::default(),
    }
}

/// Every scriptlet Godri knows, for `Engine::use_resources`. A rule naming any other
/// scriptlet does nothing.
pub fn resources() -> Vec<Resource> {
    use MimeType::{ApplicationJavascript as Script, FnJavascript as Helper};
    vec![
        resource("godri-trap.fn", &[], Helper, TRAP, &[]),
        resource("godri-watch.fn", &[], Helper, WATCH, &[]),
        resource("set-constant.js", &["set.js"], Script, SET_CONSTANT, &["godri-trap.fn"]),
        resource("abort-on-property-read.js", &["aopr.js"], Script, ABORT_READ, &["godri-trap.fn"]),
        resource("abort-on-property-write.js", &["aopw.js"], Script, ABORT_WRITE, &["godri-trap.fn"]),
        resource("remove-attr.js", &["ra.js"], Script, REMOVE_ATTR, &["godri-watch.fn"]),
        resource("remove-class.js", &["rc.js"], Script, REMOVE_CLASS, &["godri-watch.fn"]),
        resource("no-setTimeout-if.js", &["nostif.js"], Script, NO_TIMEOUT, &[]),
        resource("godri-match.fn", &[], Helper, MATCHER, &[]),
        resource("abort-current-script.js", &["acs.js", "abort-current-inline-script.js", "acis.js"], Script, ABORT_CURRENT, &["godri-trap.fn", "godri-match.fn"]),
        resource("no-window-open-if.js", &["nowoif.js", "window.open-defuser.js"], Script, NO_WINDOW_OPEN, &["godri-match.fn"]),
        resource("addEventListener-defuser.js", &["aeld.js", "prevent-addEventListener.js"], Script, DEFUSE_LISTENER, &["godri-match.fn"]),
        resource("godri-node-text.fn", &[], Helper, NODE_TEXT, &[]),
        resource("remove-node-text.js", &["rmnt.js"], Script, REMOVE_NODE_TEXT, &["godri-node-text.fn", "godri-match.fn"]),
        resource("godri-request.fn", &[], Helper, REQUEST_TEST, &["godri-match.fn"]),
        resource("no-fetch-if.js", &["prevent-fetch.js"], Script, NO_FETCH, &["godri-request.fn"]),
        resource("no-xhr-if.js", &["prevent-xhr.js"], Script, NO_XHR, &["godri-request.fn"]),
        resource("replace-node-text.js", &["rpnt.js"], Script, REPLACE_NODE_TEXT, &["godri-node-text.fn", "godri-match.fn"]),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_matches_the_standard_examples() {
        let base64 = |bytes: &[u8]| {
            let mut out = String::new();
            crate::capture::push_base64(&mut out, bytes);
            out
        };
        assert_eq!(base64(b""), "");
        assert_eq!(base64(b"f"), "Zg==");
        assert_eq!(base64(b"fo"), "Zm8=");
        assert_eq!(base64(b"foo"), "Zm9v");
        assert_eq!(base64(b"foobar"), "Zm9vYmFy");
    }

    #[test]
    fn names_and_aliases_are_unique() {
        let mut seen = std::collections::HashSet::new();
        for r in resources() {
            assert!(seen.insert(r.name.clone()), "{}", r.name);
            for a in &r.aliases {
                assert!(seen.insert(a.clone()), "{a}");
            }
        }
    }
}
