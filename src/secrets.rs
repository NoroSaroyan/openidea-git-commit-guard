use crate::scan::Issue;
use regex::Regex;
use std::sync::LazyLock;

// Keep the matched text inside this module. The UI gets a rule and a byte offset.
static SIGNATURE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r#"(?x-u)
        -----BEGIN\x20(?:(?:RSA|DSA|EC|OPENSSH|ENCRYPTED)\x20)?PRIVATE\x20KEY-----
        | -----BEGIN\x20PGP\x20PRIVATE\x20KEY\x20BLOCK-----
        | \b(?i:authorization)["']?:[\x20\t]*["']?(?i:bearer|basic)[\x20\t]+[A-Za-z0-9._+/=-]{24,}
        | \bhttps://hooks\.slack\.com/services/T[A-Z0-9]{7,}/B[A-Z0-9]{7,}/[A-Za-z0-9_-]{20,}
        | \bhttps://discord(?:app)?\.com/api/webhooks/[0-9]{16,}/[A-Za-z0-9._-]{32,}
        | \beyJ[A-Za-z0-9_-]{10,}\.eyJ[A-Za-z0-9_-]{10,}\.[A-Za-z0-9_-]{20,}
        | \b(?:
            gh[pousr]_[A-Za-z0-9]{36,}
          | github_pat_[A-Za-z0-9_]{40,}
          | glpat-[A-Za-z0-9_-]{20,}
          | (?:sk|rk)_live_[A-Za-z0-9]{20,}
          | sk-(?:proj-|svcacct-|ant-)?[A-Za-z0-9_-]{40,}
          | (?:AKIA|ASIA)[A-Z0-9]{16}
          | AIza[A-Za-z0-9_-]{35}
          | xox[baprs]-[A-Za-z0-9-]{20,}
          | npm_[A-Za-z0-9]{36,}
          | pypi-[A-Za-z0-9_-]{50,}
          | hf_[A-Za-z0-9]{34}
          | dop_v1_[a-f0-9]{64}
          | SG\.[A-Za-z0-9_-]{22}\.[A-Za-z0-9_-]{43}
          | ya29\.[A-Za-z0-9_-]{40,}
          | shp(?:at|ca|pa|ss)_[a-f0-9]{32}
        )\b"#,
    )
    .unwrap()
});

static URL: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?ix-u)\b(?:https?|postgres(?:ql)?|mysql|mariadb|rediss?|amqps?|mongodb(?:\+srv)?)://
           [a-z0-9_.%+~-]*:([a-z0-9_.%+~!$&()*=,;:-]{4,})@[a-z0-9\[]",
    )
    .unwrap()
});

// Generic `token` parameters can be pagination cursors. Limit this to
// explicit credential names and recognizable cloud URL signatures.
static QUERY: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?ix-u)[?&](?:(?:x-amz|x-goog)-signature=[a-f0-9]{64,}
            |(?:access_token|private_token|api_key|client_secret)=[a-z0-9._~+/%-]{20,})",
    )
    .unwrap()
});

static ASSIGNMENT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r#"(?ix-u)\b(?:[a-z0-9_.-]+[_.-])?
        (?:password|passwd|api[_-]?key|secret[_-]?key|private[_-]?key|secret|client[_-]?secret
           |token|(?:access|refresh|auth|api)[_-]?token|_authToken|aws_secret_access_key)
        \b["']?[\x20\t]*(?::?=|:)[\x20\t]*"#,
    )
    .unwrap()
});

fn placeholder(value: &str) -> bool {
    if value.starts_with(['$', '<', '{', '%', '*'])
        || value.contains("${")
        || value.contains("{{")
        || value.contains("#{")
        || value.contains("$(")
    {
        return true;
    }
    let value = value.to_ascii_lowercase();
    matches!(
        value.as_str(),
        "password" | "password123" | "changeme" | "change_me" | "change-me" | "redacted"
    ) || [
        "your_",
        "your-",
        "example",
        "replace_me",
        "replace-me",
        "replace_with_",
        "replace-with-",
        "enc[",
        "dummy",
        "not-a-",
        "fake-",
        "/run/secrets/",
        "/var/run/secrets/",
        "/mnt/secrets-store/",
        "vault://",
        "file://",
        "op://",
        "arn:aws:secretsmanager:",
        "env://",
        "ref+vault://",
    ]
    .iter()
    .any(|s| value.starts_with(s))
}

fn literal(rest: &str, bare: bool) -> Option<&str> {
    match rest.as_bytes().first()? {
        b'"' | b'\'' | b'`' => rest[1..].split_once(&rest[..1]).map(|(value, _)| value),
        _ if bare => Some(rest.split([' ', '\t', ',', ';', '#']).next()?),
        _ => None,
    }
}

pub(crate) fn find(line: &str, literals: bool, bare: bool) -> Option<(Issue, usize)> {
    if line.len() < 12 {
        return None;
    }
    for m in SIGNATURE.find_iter(line) {
        let issue = match m.as_str() {
            "AKIAIOSFODNN7EXAMPLE" => continue,
            // A standalone header in a parser or error string isn't key material.
            // Preserve a header at end of line and escaped newlines in JSON.
            v if v.starts_with("-----")
                && m.start() != 0
                && line[m.end()..].starts_with(['"', '\'', '`', ')']) =>
            {
                continue;
            }
            v if v.starts_with("-----") => Issue::PrivateKey,
            v if v.starts_with("AKIA") || v.starts_with("ASIA") => Issue::AccessId,
            v if v.contains([' ', '\t'])
                && placeholder(v.split_ascii_whitespace().next_back()?) =>
            {
                continue;
            }
            _ => Issue::Token,
        };
        return Some((issue, m.start()));
    }
    if line.contains("://") && line.contains('@') {
        for m in URL.captures_iter(line) {
            if !placeholder(&m[1]) {
                return Some((Issue::Url, m.get(0)?.start()));
            }
        }
    }
    if line.contains("://") && line.contains('?') {
        for m in QUERY.find_iter(line) {
            if !placeholder(m.as_str().split_once('=')?.1) {
                return Some((Issue::Url, m.start() + 1));
            }
        }
    }
    if literals && line.contains([':', '=']) {
        for m in ASSIGNMENT.find_iter(line) {
            if line[..m.start()].ends_with("${") {
                continue;
            }
            let Some(value) = literal(&line[m.end()..], bare) else {
                continue;
            };
            if value.len() >= 8
                && value.bytes().any(|b| b.is_ascii_alphabetic())
                && value.bytes().any(|b| !b.is_ascii_alphabetic())
                && !value.contains([' ', '\t', '(', ')'])
                && !value.starts_with("process.env.")
                && !placeholder(value)
            {
                return Some((Issue::Literal, m.start()));
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signatures_work_even_when_literal_detection_is_off() {
        for (prefix, size) in [
            ("ghp_", 36),
            ("github_pat_", 82),
            ("glpat-", 20),
            ("sk_live_", 24),
            ("rk_live_", 24),
            ("sk-proj-", 60),
            ("sk-ant-api03-", 60),
            ("AIza", 35),
            ("xoxb-", 30),
            ("npm_", 36),
            ("pypi-", 80),
        ] {
            let line = format!("🔑 {prefix}{}", "a".repeat(size));
            assert_eq!(
                find(&line, false, false),
                Some((Issue::Token, 5)),
                "{prefix}"
            );
        }
        let id = format!("AKIA{}", "Z".repeat(16));
        assert_eq!(find(&id, false, false), Some((Issue::AccessId, 0)));
        assert_eq!(find("AKIAIOSFODNN7EXAMPLE", true, true), None);
        assert_eq!(find("ghp_short", true, true), None);
    }

    #[test]
    fn catches_authorization_headers_but_not_references_to_mounted_secrets() {
        for header in [
            "Authorization: Bearer ",
            "authorization: Basic ",
            "AUTHORIZATION: bearer ",
        ] {
            let line = format!("curl -H '{header}{}'", "z2".repeat(24));
            assert_eq!(find(&line, false, false), Some((Issue::Token, 9)));
        }
        for line in [
            "Authorization: Bearer $ACCESS_TOKEN",
            "Authorization: Basic ${AUTH}",
            "DB_PASSWORD=/run/secrets/mysql-password",
            "api_token: '/var/run/secrets/kubernetes.io/serviceaccount/token'",
            "password: vault://keys/db01",
            "token: op://automation/accounts/api-token",
            "password: arn:aws:secretsmanager:us-east-1:000000000000:secret:db",
            "password: env://local/DB_PASSWORD",
            "token: ref+vault://services/local/app#token",
            r#"client_secret = "file:///etc/keys/client-secret""#,
        ] {
            assert_eq!(find(line, true, true), None, "{line}");
        }
    }

    #[test]
    fn catches_signed_token_shapes_webhooks_and_quoted_auth_headers() {
        let body = "aB01".repeat(12);
        for line in [
            format!(r#"{{"Authorization": "Bearer {body}"}}"#),
            format!("headers = {{'authorization': 'Basic {body}=='}}"),
            format!("https://hooks.slack.com/services/T00000000/B00000000/{body}"),
            format!("https://discord.com/api/webhooks/123456789012345678/{body}"),
            format!("eyJ{body}.eyJ{body}.{body}"),
        ] {
            assert_eq!(find(&line, false, false).unwrap().0, Issue::Token);
        }
        for line in [
            "https://hooks.slack.com/services/${SLACK_PATH}",
            "https://discord.com/api/webhooks/123456789012345678/<token>",
            "https://example.com/api/webhooks/123456789012345678/notifications",
            "https://hooks.slack.com/services/TEAM/CHANNEL/KEY",
            "eyJnot.a.real-token",
            r#"{"Authorization": "Bearer ${API_TOKEN}"}"#,
            "authorization: 'Basic ' + encode(user)",
        ] {
            assert_eq!(find(line, true, true), None, "{line}");
        }
    }

    #[test]
    fn detects_private_material_but_allows_certificates_and_public_keys() {
        for kind in ["", "OPENSSH ", "RSA ", "EC ", "DSA ", "ENCRYPTED "] {
            let header = format!("-----BEGIN {kind}PRIVATE KEY-----");
            assert_eq!(find(&header, false, false), Some((Issue::PrivateKey, 0)));
        }
        for header in ["-----BEGIN PUBLIC KEY-----", "-----BEGIN CERTIFICATE-----"] {
            assert_eq!(find(header, true, true), None);
        }
    }

    #[test]
    fn distinguishes_quoted_header_constants_from_key_material() {
        let header = "-----BEGIN PRIVATE KEY-----";
        for line in [
            format!("const HEADER = '{header}';"),
            format!(r#"if line.starts_with("{header}") {{"#),
            format!(r#"Error("Invalid key (expected {header})")"#),
            format!("TrimPrefix(key, `{header}`)"),
        ] {
            assert_eq!(find(&line, true, false), None);
        }
        for line in [
            header.to_string(),
            format!("  {header}  "),
            format!("key = '''{header}"),
            format!(r#"{{"private_key":"{header}\nsynthetic\n"}}"#),
            format!("const HEADER = '{header}'; const key = `{header}"),
        ] {
            assert_eq!(find(&line, false, false).unwrap().0, Issue::PrivateKey);
        }
    }

    #[test]
    fn common_service_credentials_are_detected_without_a_variable_name() {
        for sample in [
            format!("hf_{}", "a".repeat(34)),
            format!("dop_v1_{}", "0a".repeat(32)),
            format!("SG.{}.{}", "z".repeat(22), "A".repeat(43)),
            format!("ya29.{}", "aB01".repeat(18)),
            format!("shpat_{}", "a7".repeat(16)),
        ] {
            assert_eq!(find(&sample, false, false), Some((Issue::Token, 0)));
        }
        for example in [
            "hf_small",
            "SG.example.test",
            "dop_v1_id",
            "SK0123456789",
            "Authorization: Bearer YOUR_REALLY_LONG_ACCESS_TOKEN",
            "authorization: Basic REPLACE_ME_WITH_A_LONG_TOKEN",
        ] {
            assert_eq!(find(example, true, true), None, "{example}");
        }
    }

    #[test]
    fn signed_and_credentialed_urls_in_code_and_docs_do_not_need_assignment_detection() {
        let value = "aB01".repeat(16);
        for field in [
            "X-Amz-Signature",
            "X-Goog-Signature",
            "api_key",
            "access_token",
            "private_token",
            "client_secret",
        ] {
            let line = format!("fetch('https://api.example.test/v1?x=1&{field}={value}');");
            let (kind, column) = find(&line, false, false).unwrap();
            assert_eq!(kind, Issue::Url);
            assert_eq!(column, line.find(field).unwrap());
        }
        for line in [
            "https://api.example.test/?access_token=YOUR_LONG_ACCESS_TOKEN_123",
            "https://api.example.test/?access_token=${ACCESS_TOKEN}",
            "https://api.example.test/?client_secret=<put-your-secret-here>",
            "https://api.example.test/?api_key=short-example",
            "https://api.example.test/?token=0a1234b5678c9012d3456e7890",
            "https://api.example.test/?X-Amz-Signature=not-a-signature",
            "https://api.example.test/?next_page_token=b2a932461eeeeac9c678ff",
        ] {
            assert_eq!(find(line, false, false), None, "{line}");
        }
    }

    #[test]
    fn checks_urls_and_config_assignments_without_matching_variables() {
        assert_eq!(
            find("x: postgres://db:sample9!@localhost/app", false, false),
            Some((Issue::Url, 3))
        );
        for line in [
            "DB_PASSWORD=synthetic-38",
            "spring.datasource.password: synthetic-38",
            "api-key: 'synthetic-38'",
            r#"{"clientSecret": "synthetic-38"}"#,
            r#"token := "synthetic-38""#,
            "//registry.example.com/:_authToken=synthetic-38",
        ] {
            assert_eq!(find(line, true, true).unwrap().0, Issue::Literal, "{line}");
            assert_eq!(find(line, false, true), None);
        }
        assert_eq!(find("token = some_variable", true, false), None);
        let line = r#"password = "${VAR}"; token = "synthetic-38""#;
        assert_eq!(find(line, true, false), Some((Issue::Literal, 21)));
    }

    #[test]
    fn skips_documentation_placeholders_indirection_and_masking() {
        for line in [
            "API_KEY=${API_KEY:-default}",
            "API_KEY=YOUR_API_KEY",
            "API_KEY=************",
            "password: <set-this>",
            "TOKEN = process.env.MY_TOKEN",
            "url: https://example.com:443/a@b",
            "url: https://user:${PASSWORD}@server",
            "url: https://user:password@server",
            "password = 'change-me'",
            "passwd = env('DB_PASS')",
            "api_key = os.getenv('API_KEY')",
            "api_key: !vault",
            "API_TOKEN = ${{ secrets.RELEASE_TOKEN }}",
            "API_KEY=/var/run/secrets/acme/api-key",
            "API_KEY=REPLACE_WITH_A_KEY",
            "token = \"<your-token-here>\"",
            "token = \"{{ vault.token }}\"",
            "password: ENC[AES256_GCM,data:synthetic,tag:synthetic]",
            "token: 'ENC(encrypted-placeholder)'",
            "key: 'No network needed'",
            "token = `Bearer ${accessToken}`",
            r#"secretName: "app-secret-123""#,
            "secret: ${{ secrets.MY_SECRET }}",
        ] {
            assert_eq!(find(line, true, true), None, "{line}");
        }
    }
}
