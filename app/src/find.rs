//! Find in page. The search is a small script built here and run in the page; its answer
//! comes back as a count for the UI. Chromium uses `window.find`; Servo has none, so its
//! script walks the text nodes and wraps matches in `<mark>` itself.

use serde::{Deserialize, Serialize};

/// Longest search text sent to a page.
const MAX_CHARS: usize = 256;

/// What the UI learns about a search.
#[derive(Debug, PartialEq, Eq, Deserialize, Serialize)]
pub struct FindResult {
    /// How many times the text occurs in the page text.
    pub n: u32,
    /// True when a match was selected and scrolled into view.
    pub ok: bool,
}

/// Lower case, without accents, so "acao" and "ação" count the same.
/// Used by both engines. `NFD` splits each accent off its letter, then the mark is dropped.
const FOLD_JS: &str = r#"var fold=function(t){return t.normalize('NFD').replace(/[\u0300-\u036f]/g,'').toLowerCase();};"#;

const CHROME_FIND: &str = r#"(function(q,back,clear){try{var s=window.getSelection();
if(clear||!q){s.removeAllRanges();window.__godriFold=null;return {n:0,ok:false};}
FOLD
var raw=document.body?document.body.innerText:'',c=window.__godriFold;if(!c||c.raw!==raw){c=window.__godriFold={raw:raw,f:fold(raw)};}
var body=c.f,lq=fold(q),n=0,i=0;
if(lq){while((i=body.indexOf(lq,i))>=0){n++;i+=lq.length;}}
var ok=!!lq&&window.find(q,false,back,true,false,false,false);
return {n:n,ok:ok};}catch(e){return null;}})"#;

/// Script for one search step. `clear` drops the selection instead of searching.
/// Chromium counts with the accent-free text. `window.find` already ignores accents.
pub fn script(text: &str, backwards: bool, clear: bool) -> String {
    let text: String = text.chars().take(MAX_CHARS).collect();
    let quoted = serde_json::to_string(&text).unwrap_or_else(|_| "\"\"".into());
    let body = CHROME_FIND.replace("FOLD", FOLD_JS);
    format!("{body}({quoted},{backwards},{clear})")
}

/// Script for one search step in Servo (no `window.find` there). It marks every match of the
/// text inside single text nodes (a match split across elements is missed), colours the
/// current one, scrolls to it, and answers with the JSON text `{"n":..,"ok":..}`. The same
/// text again steps to the next match; new text or `clear` removes the old marks first.
pub fn servo_script(text: &str, backwards: bool, clear: bool) -> String {
    let text: String = text.chars().take(MAX_CHARS).collect();
    let quoted = serde_json::to_string(&text).unwrap_or_else(|_| "\"\"".into());
    let body = SERVO_FIND.replace("FOLD", FOLD_JS);
    format!("{body}({quoted},{backwards},{clear})")
}

/// Each folded unit of the node text maps to the original UTF-16 range of the code point it
/// came from, so a match in the folded text can be cut out of the original node.
const SERVO_FIND: &str = r#"(function(q,back,clear){try{
var st=window.__godriFind||(window.__godriFind={q:'',marks:[],i:-1});
var plain='background:#ffd54a;color:#000',cur='background:#ff9632;color:#000';
var undo=function(){st.marks.forEach(function(m){var p=m.parentNode;if(!p)return;p.replaceChild(document.createTextNode(m.textContent),m);p.normalize();});st.marks=[];st.i=-1;};
var answer=function(n){return JSON.stringify({n:n,ok:n>0});};
FOLD
if(clear||!q){undo();st.q='';return JSON.stringify({n:0,ok:false});}
var lq=fold(q);
if(!lq){undo();st.q='';return answer(0);}
var live=st.marks.length>0&&st.marks.every(function(m){return m.isConnected;});
if(st.q!==lq||!live){
undo();st.q=lq;
var skip=/^(SCRIPT|STYLE|NOSCRIPT|TEXTAREA|MARK)$/,nodes=[];
var w=document.createTreeWalker(document.body||document.documentElement,NodeFilter.SHOW_TEXT,null);
for(var n=w.nextNode();n;n=w.nextNode()){if(!skip.test(n.parentNode.nodeName))nodes.push(n);}
for(var k=0;k<nodes.length&&st.marks.length<2000;k++){
var node=nodes[k],v=node.nodeValue,fs='',map=[];
for(var p=0;p<v.length;){var cp=v.codePointAt(p),ch=String.fromCodePoint(cp),f=fold(ch);
for(var u=0;u<f.length;u++)map.push(p,p+ch.length);
fs+=f;p+=ch.length;}
var at=[],i=0;
while((i=fs.indexOf(lq,i))>=0){at.push(i);i+=lq.length;}
var group=[];
for(var j=at.length-1;j>=0;j--){
var s=map[2*at[j]],e=map[2*(at[j]+lq.length-1)+1];
var tail=node.splitText(s);tail.splitText(e-s);
var m=document.createElement('mark');m.style.cssText=plain;
tail.parentNode.insertBefore(m,tail);m.appendChild(tail);group.unshift(m);}
st.marks=st.marks.concat(group);}
st.i=-1;}
var total=st.marks.length;
if(!total)return answer(0);
if(st.i>=0)st.marks[st.i].style.cssText=plain;
st.i=st.i<0?(back?total-1:0):(st.i+(back?-1:1)+total)%total;
var now=st.marks[st.i];now.style.cssText=cur;
try{now.scrollIntoView({block:'center'});}catch(e){}
return answer(total);
}catch(e){return JSON.stringify({n:0,ok:false});}})"#;

/// Reads the page's answer. Page scripts can lie, so only the two known
/// fields (`n`, `ok`) survive, and the UI gets a freshly serialised copy.
pub fn parse_result(json: &str) -> Option<String> {
    let result: FindResult = serde_json::from_str(json).ok()?;
    serde_json::to_string(&result).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quotes_the_search_text_as_a_js_string() {
        let s = script("a\"b\\c\n", false, false);
        assert!(s.contains(r#"("a\"b\\c\n",false,false)"#), "{s}");
    }

    #[test]
    fn the_servo_script_gets_the_same_arguments() {
        assert!(servo_script("a\"b", true, false).ends_with("(\"a\\\"b\",true,false)"));
        assert!(servo_script("x", false, true).ends_with("(\"x\",false,true)"));
        assert_eq!(servo_script(&"a".repeat(1000), false, false).matches("(\"aaaa").count(), 1);
        assert!(servo_script(&"a".repeat(1000), false, false).len() < SERVO_FIND.len() + FOLD_JS.len() + MAX_CHARS + 64);
    }

    #[test]
    fn passes_direction_and_clear() {
        assert!(script("x", true, false).ends_with("(\"x\",true,false)"));
        assert!(script("x", false, true).ends_with("(\"x\",false,true)"));
    }

    #[test]
    fn long_text_is_cut() {
        let s = script(&"a".repeat(1000), false, false);
        assert_eq!(s.matches('a').count() - script("", false, false).matches('a').count(), MAX_CHARS);
    }

    #[test]
    fn keeps_only_known_fields_of_the_answer() {
        assert_eq!(parse_result(r#"{"n":3,"ok":true,"x":"<script>"}"#).as_deref(), Some(r#"{"n":3,"ok":true}"#));
        assert_eq!(parse_result(r#"{"n":12,"ok":true,"at":3}"#).as_deref(), Some(r#"{"n":12,"ok":true}"#));
        assert_eq!(parse_result(r#"{"n":12,"ok":true,"at":3,"x":"<script>"}"#).as_deref(), Some(r#"{"n":12,"ok":true}"#));
        assert_eq!(parse_result(r#"{"n":0,"ok":false,"at":null}"#).as_deref(), Some(r#"{"n":0,"ok":false}"#));
        assert_eq!(parse_result("null"), None);
        assert_eq!(parse_result(r#"{"n":-1,"ok":true}"#), None);
        assert_eq!(parse_result(r#"{"n":"9","ok":true}"#), None);
    }

    #[test]
    fn chromium_script_keeps_query_and_returns_null_on_error() {
        let s = script("needle", false, false);
        assert!(s.contains(r#"("needle",false,false)"#), "{s}");
        assert!(s.contains("catch(e){return null;}"), "{s}");
    }

    #[test]
    fn both_engines_fold_the_query_and_the_text_the_same_way() {
        let c = script("ação", false, false);
        let v = servo_script("ação", false, false);
        for s in [&c, &v] {
            assert!(s.contains("normalize('NFD')"), "{s}");
            assert!(s.contains(r"[\u0300-\u036f]"), "{s}");
            assert!(s.contains("fold(q)") || s.contains("fold(q),") || s.contains("lq=fold(q)"), "{s}");
        }
    }

    #[test]
    fn servo_maps_folded_offsets_back_to_the_original_text() {
        assert!(servo_script("x", false, false).contains("map.push(p,p+ch.length)"));
    }

    #[test]
    fn chromium_script_reuses_the_folded_text_between_steps() {
        let s = script("abc", false, false);
        assert!(s.contains("window.__godriFold"), "{s}");
        assert!(s.contains("c.raw!==raw"), "{s}");
    }

    #[test]
    fn chromium_script_counts_the_visible_text_only() {
        let s = script("needle", false, false);
        assert!(s.contains("innerText"), "{s}");
        assert!(!s.contains("createRange"), "{s}");
        assert!(!s.contains("Math.min"), "{s}");
    }
}
