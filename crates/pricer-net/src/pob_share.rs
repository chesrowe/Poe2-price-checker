//! Sharing a Path of Building build as a link, as PoB's Import/Export tab
//! does ("Share"): its build code sent to pobb.in or poe.ninja, which
//! answer with the link's id (pobb.in) or the whole link (poe.ninja). Only
//! ever sent when the user asks: a shared build is public.

use std::time::Duration;

use reqwest::Url;

use crate::error::NetError;
use crate::http::{self, read_body};

/// The sites PoB shares a build on that the app offers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShareSite {
    PobbIn,
    PoeNinja,
}

impl ShareSite {
    pub const ALL: [ShareSite; 2] = [ShareSite::PobbIn, ShareSite::PoeNinja];

    pub fn label(self) -> &'static str {
        match self {
            ShareSite::PobbIn => "pobb.in",
            ShareSite::PoeNinja => "poe.ninja",
        }
    }

    /// The site itself (a stand-in's address replaces it in tests).
    pub fn base(self) -> &'static str {
        match self {
            ShareSite::PobbIn => "https://pobb.in/",
            ShareSite::PoeNinja => "https://poe.ninja/",
        }
    }

    fn service(self) -> &'static str {
        self.label()
    }

    /// Where the code is posted, from the site's base.
    fn post_path(self) -> &'static str {
        match self {
            ShareSite::PobbIn => "pob/",
            ShareSite::PoeNinja => "poe2/pob/api/upload",
        }
    }
}

/// A few KB up and a short answer: a little longer than a search, as
/// PoB allows.
const TIMEOUT: Duration = Duration::from_secs(30);

/// Shares the build `code` on `site` (at `base`, normally
/// [`ShareSite::base`]); the link to it.
pub async fn share(
    contact_email: &str,
    site: ShareSite,
    base: &str,
    code: &str,
) -> Result<String, NetError> {
    let service = site.service();
    let bad = |message: String| NetError::Unexpected { service, message };
    let code = code.trim();
    if code.is_empty() {
        return Err(bad("no build code to share".into()));
    }
    let url = Url::parse(base)
        .and_then(|b| b.join(site.post_path()))
        .map_err(|e| bad(format!("bad address: {e}")))?;
    let client = http::client_with_timeout(contact_email, TIMEOUT)?;
    let request = match site {
        // As PoB posts it: the code is the whole body.
        ShareSite::PobbIn => client.post(url).body(code.to_owned()),
        // `code=<code>`; a build code is base64url, nothing to escape.
        ShareSite::PoeNinja => client
            .post(url)
            .header(
                reqwest::header::CONTENT_TYPE,
                "application/x-www-form-urlencoded",
            )
            .body(format!("code={code}")),
    };
    let response = request.send().await.map_err(|e| NetError::Network {
        service,
        message: e.to_string(),
    })?;
    let (status, body) = read_body(service, response).await?;
    if !status.is_success() {
        return Err(NetError::Status {
            service,
            status: status.as_u16(),
        });
    }
    link_from(site, base, body.trim()).ok_or_else(|| {
        bad(format!(
            "unexpected answer: {}",
            body.chars().take(120).collect::<String>()
        ))
    })
}

/// The link from the site's answer: pobb.in answers the id, poe.ninja the
/// link itself (PoB's `codeOut` prefix).
fn link_from(site: ShareSite, base: &str, answer: &str) -> Option<String> {
    let ok = |s: &str| {
        !s.is_empty() && s.len() < 300 && !s.contains(char::is_whitespace) && !s.contains('<')
    };
    if !ok(answer) {
        return None;
    }
    match site {
        ShareSite::PobbIn => {
            let id = answer.trim_start_matches('/');
            Url::parse(base).ok()?.join(id).ok().map(String::from)
        }
        ShareSite::PoeNinja => answer.starts_with("http").then(|| answer.to_owned()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use wiremock::matchers::{body_string, header, method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    #[tokio::test]
    async fn pobb_in_takes_the_code_as_the_body_and_answers_its_id() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/pob/"))
            .and(body_string("eJzLSM3JyVcozy_KSQEAGgQEXQ"))
            .respond_with(ResponseTemplate::new(200).set_body_string("AbCd123"))
            .expect(1)
            .mount(&server)
            .await;
        let base = format!("{}/", server.uri());
        let link = share(
            "me@example.com",
            ShareSite::PobbIn,
            &base,
            " eJzLSM3JyVcozy_KSQEAGgQEXQ\n",
        )
        .await
        .unwrap();
        assert_eq!(link, format!("{base}AbCd123"));
    }

    #[tokio::test]
    async fn poe_ninja_takes_a_form_and_answers_the_link() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/poe2/pob/api/upload"))
            .and(header("content-type", "application/x-www-form-urlencoded"))
            .and(body_string("code=eJzLSM3"))
            .respond_with(
                ResponseTemplate::new(200).set_body_string("https://poe.ninja/poe2/pob/1a2b"),
            )
            .mount(&server)
            .await;
        let link = share(
            "me@example.com",
            ShareSite::PoeNinja,
            &format!("{}/", server.uri()),
            "eJzLSM3",
        )
        .await
        .unwrap();
        assert_eq!(link, "https://poe.ninja/poe2/pob/1a2b");
    }

    #[tokio::test]
    async fn a_refusal_or_a_page_is_an_error_not_a_link() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/pob/"))
            .respond_with(ResponseTemplate::new(500))
            .mount(&server)
            .await;
        let base = format!("{}/", server.uri());
        let e = share("me@example.com", ShareSite::PobbIn, &base, "x")
            .await
            .unwrap_err();
        assert!(matches!(e, NetError::Status { status: 500, .. }), "{e:?}");
        assert!(
            share("me@example.com", ShareSite::PobbIn, &base, "  ")
                .await
                .is_err()
        );
        assert_eq!(
            link_from(ShareSite::PobbIn, &base, "<html>nope</html>"),
            None
        );
        assert_eq!(link_from(ShareSite::PoeNinja, &base, "1a2b"), None);
    }

    #[tokio::test]
    async fn nothing_is_sent_without_a_contact() {
        let e = share("", ShareSite::PobbIn, "https://pobb.in/", "abc")
            .await
            .unwrap_err();
        assert!(matches!(e, NetError::NoContact), "{e:?}");
    }
}
