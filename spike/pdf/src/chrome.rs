//! Markdown to HTML (DocExport's CSS) to PDF in a headless Chromium kept running between exports. JavaScript is off
//! and the content security policy blocks every request except inline images.
use crate::doc::{events, Fixture};
use base64::Engine as _;
use chromiumoxide::cdp::browser_protocol::emulation::SetScriptExecutionDisabledParams;
use chromiumoxide::cdp::browser_protocol::page::PrintToPdfParams;
use chromiumoxide::{Browser, BrowserConfig};
use futures::StreamExt;
use pulldown_cmark::{CowStr, Event, Tag};

pub struct Chrome {
    browser: Browser,
}

impl Chrome {
    pub async fn launch() -> Self {
        let config = BrowserConfig::builder()
            .chrome_executable("/usr/bin/chromium-headless-shell")
            .no_sandbox() // the container has no user namespaces for Chrome's sandbox
            .args(["--disable-gpu", "--disable-dev-shm-usage"])
            .build()
            .unwrap();
        let (browser, mut handler) = Browser::launch(config).await.expect("launch chromium");
        tokio::spawn(async move { while handler.next().await.is_some() {} });
        Chrome { browser }
    }

    pub async fn pdf(&self, fx: &Fixture) -> Vec<u8> {
        let page = self.browser.new_page("about:blank").await.unwrap();
        page.execute(SetScriptExecutionDisabledParams::new(true)).await.unwrap();
        page.set_content(html(fx)).await.unwrap();
        let params = PrintToPdfParams { prefer_css_page_size: Some(true), print_background: Some(true), ..Default::default() };
        let pdf = page.pdf(params).await.unwrap();
        page.close().await.unwrap();
        pdf
    }
}

fn escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

fn html(fx: &Fixture) -> String {
    let mut body = String::new();
    for part in &fx.parts {
        body += &format!("<section class=\"doc\"><h1 class=\"title\">{}</h1>", escape(&part.title));
        let parsed = events(&part.markdown).map(|e| match e {
            Event::Start(Tag::Image { link_type, dest_url, title, id }) => {
                let bytes = &fx.images[dest_url.trim_start_matches("attachment:")];
                let data = format!("data:image/png;base64,{}", base64::engine::general_purpose::STANDARD.encode(bytes));
                Event::Start(Tag::Image { link_type, dest_url: CowStr::from(data), title, id })
            }
            e => e,
        });
        pulldown_cmark::html::push_html(&mut body, parsed);
        body += "</section>";
    }
    format!(
        r#"<!doctype html><html lang="vi"><head><meta charset="UTF-8">
<meta http-equiv="Content-Security-Policy" content="default-src 'none'; img-src data:; style-src 'unsafe-inline'">
<style>
@page {{ size: A4; margin: 18mm 16mm; }}
body {{ margin: 0; font-family: 'DejaVu Sans'; font-size: 10.5pt; line-height: 1.45; color: #1c1917; font-variant-ligatures: none; }}
section.doc + section.doc {{ page-break-before: always; }}
h1.title {{ font-size: 20pt; margin: 0 0 10pt; }}
h1 {{ font-size: 16pt; }} h2 {{ font-size: 13.5pt; }} h3 {{ font-size: 12pt; }}
code, pre {{ font-family: 'DejaVu Sans Mono'; font-size: 9pt; }}
pre {{ background: #f5f5f4; padding: 6pt; white-space: pre-wrap; }}
table {{ border-collapse: collapse; width: 100%; }} th, td {{ border: 1px solid #d6d3d1; padding: 3pt 5pt; text-align: left; }}
img {{ max-width: 100%; }}
blockquote {{ border-left: 3pt solid #d6d3d1; margin-left: 0; padding-left: 8pt; color: #57534e; }}
</style></head><body>{body}</body></html>"#
    )
}
