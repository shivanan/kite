//! Turns untrusted email HTML into a page for the sandboxed reader frame.
//!
//! Three independent layers: this sanitiser, the page's content security policy,
//! and the frame's sandbox (no scripts, no access to Kite).

use std::collections::HashSet;

const POLICY: &str = "default-src 'none'; img-src data:; style-src 'unsafe-inline'";

pub fn render(untrusted: &str) -> String {
    format!(
        "<!doctype html><html><head><meta charset=\"utf-8\">\
         <meta http-equiv=\"Content-Security-Policy\" content=\"{POLICY}\">\
         <style>body{{font:14px/1.5 -apple-system,sans-serif;margin:16px;overflow-wrap:anywhere}}\
         img{{max-width:100%}}</style></head><body>{}</body></html>",
        sanitise(untrusted)
    )
}

pub fn sanitise(untrusted: &str) -> String {
    ammonia::Builder::default()
        .url_schemes(HashSet::from(["http", "https", "mailto", "cid"]))
        .add_generic_attributes(["style", "align", "valign", "bgcolor", "width", "height"])
        // Lets the app see link clicks and open them in the browser.
        .set_tag_attribute_value("a", "target", "_top")
        .clean(untrusted)
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn active_content_is_removed() {
        let html = sanitise(
            r#"<p onclick="x()">Hi</p><script>evil()</script><img src=x onerror="evil()">
               <iframe src="https://evil.test"></iframe><form action="https://evil.test"><input></form>
               <meta http-equiv="refresh" content="0;url=https://evil.test"><base href="https://evil.test">
               <a href="javascript:evil()">a</a><svg onload="evil()"></svg><object data="x"></object>"#,
        );
        for bad in ["evil", "onclick", "onerror", "<script", "<iframe", "<form", "<input", "<meta", "<base", "<svg", "<object"] {
            assert!(!html.contains(bad), "{bad} survived in {html}");
        }
        assert!(html.contains("Hi"));
    }

    #[test]
    fn layout_and_links_survive() {
        let html = sanitise(r#"<td style="color:red">x</td><a href="https://a.test/">y</a>"#);
        assert!(html.contains("https://a.test/") && html.contains(r#"target="_top""#));
        let html = sanitise(r#"<table><tr><td style="color:red" bgcolor="blue">x</td></tr></table>"#);
        assert!(html.contains("color:red") && html.contains("bgcolor"));
    }
}
