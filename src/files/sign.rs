//! AWS Signature Version 4 in the query string: the presigned URLs a browser uses against R2 (or MinIO), and the ones
//! the app uses for its own requests. Only what S3 needs: an unsigned payload, `host` and maybe `content-type` signed.
use chrono::{DateTime, Utc};
use hmac::{Hmac, Mac};
use sha2::{Digest, Sha256};

pub struct Credentials<'a> {
    pub key: &'a str,
    pub secret: &'a str,
    pub region: &'a str,
}

/// What to sign. `host` is as the client will send it (with the port when it is not the scheme's default), `path` is
/// not yet encoded, and `query` holds the request's own parameters.
pub struct Request<'a> {
    pub method: &'a str,
    pub scheme: &'a str,
    pub host: &'a str,
    pub path: &'a str,
    pub query: Vec<(String, String)>,
    /// Signed, so the client must send the same value.
    pub content_type: Option<&'a str>,
    pub at: DateTime<Utc>,
    pub expires_secs: u64,
}

/// RFC 3986 encoding as SigV4 wants it: everything but unreserved characters, and `/` kept when `path` is set.
pub fn encode(text: &str, path: bool) -> String {
    let mut out = String::with_capacity(text.len());
    for b in text.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(b as char),
            b'/' if path => out.push('/'),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn hmac(key: &[u8], data: &str) -> Vec<u8> {
    let mut mac = Hmac::<Sha256>::new_from_slice(key).expect("any key length");
    mac.update(data.as_bytes());
    mac.finalize().into_bytes().to_vec()
}

/// The full URL, signature included.
pub fn presign(c: &Credentials, r: Request) -> String {
    let date = r.at.format("%Y%m%d").to_string();
    let stamp = r.at.format("%Y%m%dT%H%M%SZ").to_string();
    let scope = format!("{date}/{}/s3/aws4_request", c.region);
    let signed_headers = if r.content_type.is_some() {
        "content-type;host"
    } else {
        "host"
    };
    let mut query = r.query;
    query.extend([
        ("X-Amz-Algorithm".to_string(), "AWS4-HMAC-SHA256".to_string()),
        ("X-Amz-Credential".to_string(), format!("{}/{scope}", c.key)),
        ("X-Amz-Date".to_string(), stamp.clone()),
        ("X-Amz-Expires".to_string(), r.expires_secs.to_string()),
        ("X-Amz-SignedHeaders".to_string(), signed_headers.to_string()),
    ]);
    let mut encoded: Vec<(String, String)> = query.iter().map(|(k, v)| (encode(k, false), encode(v, false))).collect();
    encoded.sort();
    let canonical_query = encoded.iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join("&");
    let path = encode(r.path, true);
    let headers = match r.content_type {
        Some(t) => format!("content-type:{}\nhost:{}\n", t.trim(), r.host),
        None => format!("host:{}\n", r.host),
    };
    let canonical = format!(
        "{}\n{path}\n{canonical_query}\n{headers}\n{signed_headers}\nUNSIGNED-PAYLOAD",
        r.method
    );
    let to_sign = format!(
        "AWS4-HMAC-SHA256\n{stamp}\n{scope}\n{}",
        hex(&Sha256::digest(canonical.as_bytes()))
    );
    let key = hmac(&format!("AWS4{}", c.secret).into_bytes(), &date);
    let key = hmac(&key, c.region);
    let key = hmac(&key, "s3");
    let key = hmac(&key, "aws4_request");
    let signature = hex(&hmac(&key, &to_sign));
    format!(
        "{}://{}{path}?{canonical_query}&X-Amz-Signature={signature}",
        r.scheme, r.host
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    /// The example in AWS's "Authenticating Requests: Using Query Parameters" (S3 API reference).
    #[test]
    fn matches_the_aws_example() {
        let c = Credentials {
            key: "AKIAIOSFODNN7EXAMPLE",
            secret: "wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY",
            region: "us-east-1",
        };
        let url = presign(
            &c,
            Request {
                method: "GET",
                scheme: "https",
                host: "examplebucket.s3.amazonaws.com",
                path: "/test.txt",
                query: vec![],
                content_type: None,
                at: Utc.with_ymd_and_hms(2013, 5, 24, 0, 0, 0).unwrap(),
                expires_secs: 86400,
            },
        );
        assert!(
            url.ends_with("X-Amz-Signature=aeeed9bbccd4d02ee5c0109b86d86835f995330da4c265957d157751f604d404"),
            "{url}"
        );
        assert!(url.starts_with("https://examplebucket.s3.amazonaws.com/test.txt?X-Amz-Algorithm=AWS4-HMAC-SHA256"));
    }

    #[test]
    fn names_are_encoded_once_and_slashes_kept_in_paths() {
        assert_eq!(encode("p/a b/ả.png", true), "p/a%20b/%E1%BA%A3.png");
        assert_eq!(encode("a/b=c", false), "a%2Fb%3Dc");
    }
}
