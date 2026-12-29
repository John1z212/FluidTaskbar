//! Which version of the dock is the newest, from what GitHub tells of it.

use serde_json::Value;

/// The numbers of a version such as "v1.0.7".
fn numbers(version: &str) -> Option<[u32; 3]> {
    let mut parts = version.trim_start_matches('v').split('.').map(|part| part.parse().ok());
    let all = [parts.next()??, parts.next()??, parts.next()??];
    parts.next().is_none().then_some(all)
}

/// Under this name every version is published.
pub const FILE: &str = "FluidTaskbar.exe";
/// No version is larger. One that says so is not taken.
const LARGEST: u64 = 64 << 20;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Release {
    pub version: String,
    /// `None` if it cannot be told what the program must be like: then only the user can fetch it.
    pub file: Option<Published>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Published {
    pub size: usize,
    /// SHA-256.
    pub sha: [u8; 32],
}

/// The version in the `answer`, if it is newer than `mine`. It is written anew from its numbers,
/// so nothing else that came over the net is ever shown or asked for.
pub fn newer(answer: &str, mine: &str) -> Option<Release> {
    let answer: Value = serde_json::from_str(answer).ok()?;
    let theirs = numbers(answer.get("tag_name")?.as_str()?)?;
    let version = (theirs > numbers(mine)?).then(|| theirs.map(|part| part.to_string()).join("."))?;
    Some(Release { version, file: published(&answer) })
}

fn published(answer: &Value) -> Option<Published> {
    let all = answer.get("assets")?.as_array()?;
    let file = all.iter().find(|file| file.get("name").and_then(Value::as_str) == Some(FILE))?;
    let size = file.get("size")?.as_u64().filter(|size| (1..=LARGEST).contains(size))?;
    let text =
        file.get("digest")?.as_str()?.strip_prefix("sha256:").filter(|text| text.len() == 64 && text.is_ascii())?;
    let mut sha = [0; 32];
    for (byte, at) in sha.iter_mut().zip((0..64).step_by(2)) {
        *byte = u8::from_str_radix(&text[at..at + 2], 16).ok()?;
    }
    Some(Published { size: size as usize, sha })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn told(tag: &str) -> Option<String> {
        newer(&format!(r#"{{"tag_name": "{tag}", "name": "x"}}"#), "1.0.9").map(|new| new.version)
    }

    #[test]
    fn only_a_newer_version_is_told() {
        assert_eq!(told("v1.0.10").as_deref(), Some("1.0.10"), "by its numbers, not its letters");
        assert_eq!((told("1.1.0").as_deref(), told("v2.0.0").as_deref()), (Some("1.1.0"), Some("2.0.0")));
        assert!(["v1.0.9", "v1.0.8", "v0.9.99"].iter().all(|tag| told(tag).is_none()));
    }

    #[test]
    fn an_answer_that_is_none_is_nothing_new() {
        for tag in
            ["", "v", "v2", "v2.0", "v2.0.0.1", "v2.0.x", "v2.0.-1", "v2.0.99999999999", "nightly", "v2.0.0-beta"]
        {
            assert_eq!(told(tag), None, "{tag}");
        }
        for answer in ["", "<html>", "[]", "{}", r#"{"tag_name": 2}"#, r#"{"message": "rate limit"}"#] {
            assert_eq!(newer(answer, "1.0.9"), None, "{answer}");
        }
        assert_eq!(newer(r#"{"tag_name": "v2.0.0"}"#, "what"), None);
    }

    #[test]
    fn only_a_file_that_can_be_checked_is_taken() {
        let sha = "7f".repeat(32);
        let file = |name: &str, size: &str, digest: &str| {
            let file = format!(r#"{{"name": "{name}", "size": {size}, "digest": "{digest}"}}"#);
            let other = r#"{"name": "readme.txt", "size": 1}"#;
            newer(&format!(r#"{{"tag_name": "v2.0.0", "assets": [{other}, {file}]}}"#), "1.0.9").unwrap().file
        };
        let good = format!("sha256:{sha}");
        assert_eq!(file(FILE, "5698560", &good), Some(Published { size: 5698560, sha: [0x7f; 32] }));
        assert_eq!(file("Other.exe", "5698560", &good), None);
        for size in ["0", "-1", "99999999999", "null"] {
            assert_eq!(file(FILE, size, &good), None, "{size}");
        }
        for digest in ["", &*sha, "sha256:7f", "sha512:7f", &good.replace('f', "g"), &good.replace("7f7f", "é7f")] {
            assert_eq!(file(FILE, "9", digest), None, "{digest}");
        }
    }
}
