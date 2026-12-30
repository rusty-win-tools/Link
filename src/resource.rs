use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::path::Path;
use url::{Host, Url};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Kind {
    #[default]
    Note,
    File,
    Folder,
    Page,
    Web,
    Email,
}

impl Kind {
    pub const ALL: [Self; 6] = [
        Self::Note,
        Self::File,
        Self::Folder,
        Self::Page,
        Self::Web,
        Self::Email,
    ];

    pub fn title(self) -> &'static str {
        match self {
            Self::Note => "Note",
            Self::File => "File",
            Self::Folder => "Folder",
            Self::Page => "PDF page",
            Self::Web => "Web link",
            Self::Email => "Email",
        }
    }

    pub fn local(self) -> bool {
        matches!(self, Self::File | Self::Folder | Self::Page)
    }

    pub fn for_file(path: &str) -> Self {
        if path.to_ascii_lowercase().ends_with(".pdf") {
            Self::Page
        } else {
            Self::File
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub enum Reference {
    Note,
    File(String),
    Folder(String),
    Pdf { path: String, page: u32 },
    Web(String),
    Email(String),
}

pub fn hidden(text: &str) -> bool {
    text.chars().any(|ch| {
        ch.is_control()
            || matches!(ch, '\u{061c}' | '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{feff}')
    })
}

pub fn local_path(path: &str) -> Result<String> {
    let path = path.replace('/', "\\");
    let bytes = path.as_bytes();
    ensure!(
        (3..=8192).contains(&bytes.len())
            && bytes[0].is_ascii_alphabetic()
            && bytes[1..3] == *b":\\"
            && !hidden(&path)
            && !path[3..].contains([':', '"', '*', '?', '<', '>', '|']),
        r"Enter a full local drive path like C:\Work\notes.txt. Network and device paths aren't supported."
    );
    let mut output = format!("{}:\\", (bytes[0] as char).to_ascii_uppercase());
    for part in path[3..].split('\\').filter(|part| !part.is_empty()) {
        let base = part
            .split('.')
            .next()
            .unwrap_or("")
            .trim_end()
            .to_ascii_uppercase();
        let device = matches!(
            base.as_str(),
            "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
        ) || base
            .strip_prefix("COM")
            .or_else(|| base.strip_prefix("LPT"))
            .is_some_and(|s| {
                matches!(
                    s,
                    "0" | "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
                )
            });
        ensure!(
            !device && !part.ends_with([' ', '.']),
            "Remove device names, . or .. segments and trailing dots or spaces."
        );
        if !output.ends_with('\\') {
            output.push('\\');
        }
        output.push_str(part);
    }
    Ok(output)
}

fn web(value: &str) -> Result<Url> {
    let (scheme, rest) = value
        .split_once("://")
        .context("Include http:// or https://.")?;
    let lower = value.to_ascii_lowercase();
    ensure!(
        (scheme.eq_ignore_ascii_case("https") || scheme.eq_ignore_ascii_case("http"))
            && !rest.starts_with('/')
            && !rest
                .split(['/', '?', '#'])
                .next()
                .unwrap_or_default()
                .contains('@')
            && !value.chars().any(char::is_whitespace)
            && !value.contains(['\\', '"'])
            && !["%00", "%0d", "%0a"].iter().any(|s| lower.contains(s)),
        "Use a full HTTP(S) URL without credentials, spaces or backslashes."
    );
    let url = Url::parse(value).context("Invalid web URL.")?;
    ensure!(
        url.has_host() && url.username().is_empty() && url.password().is_none(),
        "Provide a web host without credentials."
    );
    Ok(url)
}

fn email(value: &str) -> Result<String> {
    if value.contains("://") {
        let url = web(value)?;
        ensure!(
            url.scheme() == "https",
            "An email permalink must use HTTPS."
        );
        return Ok(url.into());
    }
    let address = match value.split_once(':') {
        Some((scheme, to)) if scheme.eq_ignore_ascii_case("mailto") => to,
        _ => value,
    };
    let (name, host) = address
        .split_once('@')
        .context("Use a single email address or HTTPS message link.")?;
    ensure!(
        (1..=64).contains(&name.len())
            && !name.starts_with('.')
            && !name.ends_with('.')
            && !name.contains("..")
            && name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"._+-".contains(&b))
            && !host.contains(['%', '?', '#', '@', ',', ';']),
        "Use one simple address without display names, headers or extra recipients."
    );
    let Host::Domain(domain) = Host::parse(host).context("Invalid mail domain.")? else {
        anyhow::bail!("Use a mail domain name, not an IP address.");
    };
    ensure!(
        domain.len() <= 253
            && domain.split('.').all(|s| {
                !s.is_empty()
                    && s.len() <= 63
                    && !s.starts_with('-')
                    && !s.ends_with('-')
                    && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
            }),
        "Invalid mail domain."
    );
    Ok(format!("mailto:{name}@{domain}"))
}

impl Reference {
    pub fn parse(kind: Kind, text: &str, page: u32) -> Result<Self> {
        let text = if kind == Kind::Note { "" } else { text.trim() };
        ensure!(
            text.len() <= 8192 && !hidden(text),
            "Use a shorter reference without control or directional characters."
        );
        let path = || {
            local_path(
                text.strip_prefix('"')
                    .and_then(|s| s.strip_suffix('"'))
                    .unwrap_or(text),
            )
        };
        match kind {
            Kind::Note => Ok(Self::Note),
            Kind::File => Ok(Self::File(path()?)),
            Kind::Folder => Ok(Self::Folder(path()?)),
            Kind::Page => {
                let path = path()?;
                ensure!(Kind::for_file(&path) == Kind::Page, "Choose a .pdf file.");
                ensure!(
                    (1..=999_999).contains(&page),
                    "Page must be between 1 and 999999."
                );
                Ok(Self::Pdf { path, page })
            }
            Kind::Web => Ok(Self::Web(web(text)?.into())),
            Kind::Email => Ok(Self::Email(email(text)?)),
        }
    }

    pub fn validate(&self) -> Result<()> {
        let canonical = Self::parse(self.kind(), self.location(), self.page())?;
        ensure!(self == &canonical, "Non-canonical or unsafe reference.");
        Ok(())
    }

    pub fn kind(&self) -> Kind {
        match self {
            Self::Note => Kind::Note,
            Self::File(_) => Kind::File,
            Self::Folder(_) => Kind::Folder,
            Self::Pdf { .. } => Kind::Page,
            Self::Web(_) => Kind::Web,
            Self::Email(_) => Kind::Email,
        }
    }

    pub fn location(&self) -> &str {
        match self {
            Self::Note => "",
            Self::File(v) | Self::Folder(v) | Self::Web(v) | Self::Email(v) => v,
            Self::Pdf { path, .. } => path,
        }
    }

    pub fn page(&self) -> u32 {
        if let Self::Pdf { page, .. } = self {
            *page
        } else {
            1
        }
    }

    pub fn label(&self) -> String {
        if let Self::Pdf { page, .. } = self {
            format!("PDF · p. {page}")
        } else {
            self.kind().title().to_owned()
        }
    }

    pub fn address(&self) -> Result<String> {
        if let Self::Pdf { path, page } = self {
            let mut uri =
                Url::from_file_path(path).map_err(|_| anyhow::anyhow!("Can't encode PDF path."))?;
            uri.set_fragment(Some(&format!("page={page}")));
            Ok(uri.into())
        } else {
            Ok(self.location().to_owned())
        }
    }

    pub fn default_title(&self, body: &str) -> String {
        let value = match self {
            Self::Note => body.trim().lines().next().unwrap_or_default().into(),
            Self::Web(url) | Self::Email(url) if url.starts_with("http") => Url::parse(url)
                .ok()
                .and_then(|u| u.host_str().map(str::to_owned))
                .unwrap_or_default(),
            Self::Email(address) => address.trim_start_matches("mailto:").into(),
            _ => {
                let file = Path::new(self.location())
                    .file_name()
                    .and_then(|s| s.to_str())
                    .unwrap_or(self.location());
                if let Self::Pdf { page, .. } = self {
                    format!("{file} · page {page}")
                } else {
                    file.to_owned()
                }
            }
        };
        value
            .chars()
            .take(120)
            .collect::<String>()
            .trim()
            .to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn email_separates_permalinks_from_single_recipient_drafts() {
        assert_eq!(
            Reference::parse(Kind::Email, "Me+work@Example.ORG", 1)
                .unwrap()
                .location(),
            "mailto:Me+work@example.org"
        );
        let url = "https://mail.example.org/message?m=1&folder=2";
        assert_eq!(
            Reference::parse(Kind::Email, url, 1).unwrap().location(),
            url
        );
        for unsafe_value in [
            "mailto:one@org.test?bcc=two@org.test",
            "one@org.test,two@org.test",
            "one%0A@org.test",
            "one@org.test%3Fcc=other",
            "me@example.org\nBcc:other@host",
            "http://mail.example.org/id",
        ] {
            assert!(Reference::parse(Kind::Email, unsafe_value, 1).is_err());
        }
    }

    #[test]
    fn ambiguous_and_executable_references_never_become_web_links() {
        for value in [
            "cmd:run",
            "javascript:alert(1)",
            "file:///C:/foo",
            "https://name@other",
            "http:///host",
            "https://x\\@y",
            "https://x/%0Ab",
            "https://ex\u{202e}ample.org",
        ] {
            assert!(Reference::parse(Kind::Web, value, 1).is_err(), "{value}");
        }
        for path in [
            r"\\srv\share",
            r"\\?\C:\a",
            r"C:foo",
            r"C:\A\..\b",
            r"C:\a:stream",
            r"C:\Con.txt",
            r"C:\dir.\x",
        ] {
            assert!(Reference::parse(Kind::File, path, 1).is_err(), "{path}");
        }
    }

    #[test]
    fn pdf_paths_are_encoded_before_adding_the_anchor() {
        let pdf = Reference::parse(Kind::Page, r"c:\Notes\June #2%.pdf", 37).unwrap();
        assert_eq!(
            pdf.address().unwrap(),
            "file:///C:/Notes/June%20%232%25.pdf#page=37"
        );
        assert!(Reference::parse(Kind::Page, r"C:\doc.pdf", 0).is_err());
        assert!(Reference::parse(Kind::Page, r"C:\doc.pdf.exe", 37).is_err());
    }
}
