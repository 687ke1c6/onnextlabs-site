//! The site's public addresses (PUBLIC_URL): one, or several separated by commas
//! (`http://localhost:5173,https://dev.onnextlabs.xyz`). OAuth redirect URLs are built from the
//! one the browser is using, picked by the request's host, so signing in from any of them comes
//! back to the same one. Only listed addresses are ever used: a request for another host gets the
//! first, so a forged `Host` header can't send a sign-in anywhere else.

use axum::http::{header, HeaderMap};

#[derive(Debug, Clone)]
pub struct PublicUrls {
    /// Without a trailing slash; the first is the default.
    urls: Vec<String>,
}

impl PublicUrls {
    /// A comma-separated list of `http(s)://host[:port]` addresses.
    pub fn parse(list: &str) -> Result<Self, String> {
        let urls = list
            .split(',')
            .map(|u| u.trim().trim_end_matches('/'))
            .filter(|u| !u.is_empty())
            .map(|u| {
                let ok = u.split_once("://").is_some_and(|(scheme, rest)| {
                    matches!(scheme, "http" | "https") && !rest.is_empty() && !rest.contains('/')
                });
                if ok {
                    Ok(u.to_owned())
                } else {
                    Err(format!(
                        "PUBLIC_URL entry {u:?} isn't an address like https://example.com"
                    ))
                }
            })
            .collect::<Result<Vec<_>, _>>()?;
        if urls.is_empty() {
            return Err("PUBLIC_URL is empty".into());
        }
        Ok(Self { urls })
    }

    pub fn all(&self) -> &[String] {
        &self.urls
    }

    /// The listed address whose host is the request's (`X-Forwarded-Host`, else `Host`), or the
    /// first if none is.
    pub fn for_request(&self, headers: &HeaderMap) -> &str {
        let host = headers
            .get("x-forwarded-host")
            .or_else(|| headers.get(header::HOST))
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.split(',').next())
            .map(str::trim);
        host.and_then(|h| {
            self.urls.iter().find(|u| {
                u.split_once("://")
                    .is_some_and(|(_, authority)| authority.eq_ignore_ascii_case(h))
            })
        })
        .unwrap_or(&self.urls[0])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn headers(pairs: &[(&'static str, &str)]) -> HeaderMap {
        let mut h = HeaderMap::new();
        for (k, v) in pairs {
            h.insert(*k, v.parse().unwrap());
        }
        h
    }

    #[test]
    fn picks_the_listed_address_the_browser_is_on() {
        let urls =
            PublicUrls::parse(" http://localhost:5173/ , https://dev.onnextlabs.xyz").unwrap();
        assert_eq!(
            urls.all(),
            ["http://localhost:5173", "https://dev.onnextlabs.xyz"]
        );
        assert_eq!(
            urls.for_request(&headers(&[("host", "dev.onnextlabs.xyz")])),
            "https://dev.onnextlabs.xyz"
        );
        assert_eq!(
            urls.for_request(&headers(&[("host", "localhost:5173")])),
            "http://localhost:5173"
        );
        // A proxy's forwarded host wins over its own.
        assert_eq!(
            urls.for_request(&headers(&[
                ("host", "localhost:3000"),
                ("x-forwarded-host", "Dev.OnNextLabs.xyz")
            ])),
            "https://dev.onnextlabs.xyz"
        );
    }

    #[test]
    fn an_unlisted_host_gets_the_first_address() {
        let urls = PublicUrls::parse("https://onnextlabs.xyz").unwrap();
        assert_eq!(
            urls.for_request(&headers(&[("host", "evil.example")])),
            "https://onnextlabs.xyz"
        );
        assert_eq!(
            urls.for_request(&HeaderMap::new()),
            "https://onnextlabs.xyz"
        );
    }

    #[test]
    fn bad_entries_are_refused() {
        assert!(PublicUrls::parse("").is_err());
        assert!(PublicUrls::parse("onnextlabs.xyz").is_err());
        assert!(PublicUrls::parse("https://onnextlabs.xyz/portal").is_err());
        assert!(PublicUrls::parse("ftp://onnextlabs.xyz").is_err());
    }
}
