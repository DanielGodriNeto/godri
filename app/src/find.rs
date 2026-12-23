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
    /// Position of the selected match, 1-based; absent when unknown or nothing is selected.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<u32>,
}

/// Script for one search step. `clear` drops the selection instead of searching.
pub fn script(text: &str, backwards: bool, clear: bool) -> String {
    let text: String = text.chars().take(MAX_CHARS).collect();
    let quoted = serde_json::to_string(&text).unwrap_or_else(|_| "\"\"".into());
    format!(
        "(function(q,back,clear){{try{{var s=window.getSelection();\
         if(clear||!q){{s.removeAllRanges();return {{n:0,ok:false}};}}\
         var all=document.createRange();all.selectNodeContents(document.body);\
         var body=all.toString().toLowerCase(),lq=q.toLowerCase(),n=0,i=0;\
         while((i=body.indexOf(lq,i))>=0){{n++;i+=lq.length;}}\
         var ok=window.find(q,false,back,true,false,false,false);\
         if(!ok)return {{n:n,ok:false}};\
         var r=s.getRangeAt(0),pre=document.createRange();\
         pre.setStart(document.body,0);pre.setEnd(r.startContainer,r.startOffset);\
         var before=pre.toString().toLowerCase(),at=1,j=0;\
         while((j=before.indexOf(lq,j))>=0){{at++;j+=lq.length;}}\
         at=Math.min(at,n);\
         return {{n:n,ok:true,at:at}};}}catch(e){{return null;}}}})({quoted},{backwards},{clear})"
    )
}

/// Script for one search step in Servo (no `window.find` there). It marks every match of the
/// text inside single text nodes (a match split across elements is missed), colours the
/// current one, scrolls to it, and answers with the JSON text `{"n":..,"ok":..}`. The same
/// text again steps to the next match; new text or `clear` removes the old marks first.
pub fn servo_script(text: &str, backwards: bool, clear: bool) -> String {
    let text: String = text.chars().take(MAX_CHARS).collect();
    let quoted = serde_json::to_string(&text).unwrap_or_else(|_| "\"\"".into());
    format!("{SERVO_FIND}({quoted},{backwards},{clear})")
}

const SERVO_FIND: &str = r#"(function(q,back,clear){try{
var st=window.__godriFind||(window.__godriFind={q:'',marks:[],i:-1});
var plain='background:#ffd54a;color:#000',cur='background:#ff9632;color:#000';
var undo=function(){st.marks.forEach(function(m){var p=m.parentNode;if(!p)return;p.replaceChild(document.createTextNode(m.textContent),m);p.normalize();});st.marks=[];st.i=-1;};
var answer=function(n,at){return JSON.stringify({n:n,ok:n>0,at:n>0?at:null});};
if(clear||!q){undo();st.q='';return JSON.stringify({n:0,ok:false});}
var lq=q.toLowerCase();
var live=st.marks.length>0&&st.marks.every(function(m){return m.isConnected;});
if(st.q!==lq||!live){
undo();st.q=lq;
var skip=/^(SCRIPT|STYLE|NOSCRIPT|TEXTAREA|MARK)$/,nodes=[];
var w=document.createTreeWalker(document.body||document.documentElement,NodeFilter.SHOW_TEXT,null);
for(var n=w.nextNode();n;n=w.nextNode()){if(!skip.test(n.parentNode.nodeName))nodes.push(n);}
for(var k=0;k<nodes.length&&st.marks.length<2000;k++){
var node=nodes[k],low=node.nodeValue.toLowerCase();
if(low.length!==node.nodeValue.length)continue;
var at=[],i=0;
while((i=low.indexOf(lq,i))>=0){at.push(i);i+=lq.length;}
var group=[];
for(var j=at.length-1;j>=0;j--){
var tail=node.splitText(at[j]);tail.splitText(lq.length);
var m=document.createElement('mark');m.style.cssText=plain;
tail.parentNode.insertBefore(m,tail);m.appendChild(tail);group.unshift(m);}
st.marks=st.marks.concat(group);}
st.i=-1;}
var total=st.marks.length;
if(!total)return answer(0,null);
if(st.i>=0)st.marks[st.i].style.cssText=plain;
st.i=st.i<0?(back?total-1:0):(st.i+(back?-1:1)+total)%total;
var now=st.marks[st.i];now.style.cssText=cur;
try{now.scrollIntoView({block:'center'});}catch(e){}
return answer(total,st.i+1);
}catch(e){return JSON.stringify({n:0,ok:false});}})"#;

/// Reads the page's answer. Page scripts can lie, so only the three known
/// fields (`n`, `ok`, `at`) survive, and the UI gets a freshly serialised copy.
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
        assert!(servo_script(&"a".repeat(1000), false, false).len() < SERVO_FIND.len() + 300);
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
        assert_eq!(parse_result(r#"{"n":12,"ok":true,"at":3}"#).as_deref(), Some(r#"{"n":12,"ok":true,"at":3}"#));
        assert_eq!(parse_result(r#"{"n":12,"ok":true,"at":3,"x":"<script>"}"#).as_deref(), Some(r#"{"n":12,"ok":true,"at":3}"#));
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
    fn chromium_script_counts_and_positions_on_the_same_range_basis() {
        let s = script("needle", false, false);
        assert!(s.contains("selectNodeContents"), "{s}");
        assert!(!s.contains("innerText"), "{s}");
        assert!(s.contains("Math.min(at,n)"), "{s}");
    }
}
