use crate::resource::{Kind, Reference, local_path};
use anyhow::{Context, Result, bail, ensure};
use std::{
    ffi::OsString,
    fs, io,
    os::windows::{ffi::OsStringExt, fs::MetadataExt},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    ptr::{null, null_mut},
};
use windows_sys::{
    Win32::{
        Storage::FileSystem::{FILE_ATTRIBUTE_REPARSE_POINT, GetDriveTypeW},
        System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoTaskMemFree, CoUninitialize},
        UI::{
            Shell::{
                FOLDERID_LocalAppData, FOLDERID_ProgramFiles, FOLDERID_ProgramFilesX86,
                KF_FLAG_DONT_VERIFY, SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC, SHELLEXECUTEINFOW,
                SHGetKnownFolderPath, ShellExecuteExW,
            },
            WindowsAndMessaging::SW_SHOWNORMAL,
        },
    },
    core::{GUID, w},
};

fn known_folder(id: &GUID) -> Option<PathBuf> {
    let mut ptr = null_mut();
    // The Shell returns a NUL-terminated string owned by the caller.
    unsafe {
        if SHGetKnownFolderPath(id, KF_FLAG_DONT_VERIFY as u32, null_mut(), &mut ptr) < 0 {
            return None;
        }
        let mut len = 0;
        while *ptr.add(len) != 0 {
            len += 1;
        }
        let path = OsString::from_wide(std::slice::from_raw_parts(ptr, len));
        CoTaskMemFree(ptr.cast());
        Some(path.into())
    }
}

fn pdf_browser() -> Option<PathBuf> {
    let roots = [
        known_folder(&FOLDERID_ProgramFiles),
        known_folder(&FOLDERID_ProgramFilesX86),
        known_folder(&FOLDERID_LocalAppData),
    ];
    for program in [
        r"Microsoft\Edge\Application\msedge.exe",
        r"Google\Chrome\Application\chrome.exe",
    ] {
        if let Some(path) = roots
            .iter()
            .flatten()
            .map(|p| p.join(program))
            .find(|p| p.is_file())
        {
            return Some(path);
        }
    }
    None
}

fn metadata(path: &str) -> Result<fs::Metadata> {
    ensure!(local_path(path)? == path, "Use a normalized local path.");
    let drive = [path.as_bytes()[0] as u16, 58, 92, 0];
    // Check the drive before querying any of its directories: 2 removable, 3 fixed, 5 optical.
    ensure!(
        matches!(unsafe { GetDriveTypeW(drive.as_ptr()) }, 2 | 3 | 5),
        "This isn't an available local drive."
    );
    let mut info = None;
    for part in Path::new(path)
        .ancestors()
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
    {
        let part_info = fs::symlink_metadata(part)
            .with_context(|| format!("Cannot access {}", part.display()))?;
        ensure!(
            part_info.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT == 0,
            "Use a real local copy, not a symbolic link, junction or cloud placeholder."
        );
        info = Some(part_info);
    }
    info.context("No path to check.")
}

pub fn check(reference: &Reference) -> Result<()> {
    let info = metadata(reference.location())?;
    if reference.kind() == Kind::Folder {
        ensure!(info.is_dir(), "Expected a folder, found a file.");
    } else {
        ensure!(info.is_file(), "Expected a file, found a folder.");
    }
    Ok(())
}

pub fn dropped(path: PathBuf) -> Result<Reference> {
    let path = local_path(path.to_str().context("Path isn't Unicode.")?)?;
    let kind = if metadata(&path)?.is_dir() {
        Kind::Folder
    } else {
        Kind::for_file(&path)
    };
    Reference::parse(kind, &path, 1)
}

fn document(path: &str) -> bool {
    let Some(ext) = Path::new(path).extension().and_then(|s| s.to_str()) else {
        return false;
    };
    matches!(
        ext.to_ascii_lowercase().as_str(),
        "txt"
            | "md"
            | "log"
            | "pdf"
            | "docx"
            | "xlsx"
            | "pptx"
            | "odt"
            | "ods"
            | "odp"
            | "png"
            | "jpg"
            | "jpeg"
            | "gif"
            | "bmp"
            | "tif"
            | "tiff"
            | "webp"
            | "wav"
            | "mp3"
            | "m4a"
            | "flac"
            | "mp4"
            | "mkv"
            | "webm"
            | "mov"
    )
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Intent {
    Open,
    Parent,
    WholePdf,
}

pub fn open_label(reference: &Reference) -> Option<&'static str> {
    match reference {
        Reference::Note => None,
        Reference::File(path) if !document(path) => None,
        Reference::File(_) => Some("Open file…"),
        Reference::Folder(_) => Some("Open folder…"),
        Reference::Pdf { .. } => Some("Open page…"),
        Reference::Web(_) => Some("Open web link…"),
        Reference::Email(s) if s.starts_with("mailto:") => Some("Compose draft…"),
        Reference::Email(_) => Some("Open message link…"),
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plan {
    reference: Reference,
    intent: Intent,
    pub description: &'static str,
    pub program: Option<PathBuf>,
    pub address: String,
}

impl Plan {
    pub fn prepare(reference: Reference, intent: Intent) -> Result<Self> {
        reference.validate()?;
        let mut address = reference.location().to_owned();
        let mut program = None;
        let description = match (&reference, intent) {
            (Reference::File(path) | Reference::Pdf { path, .. }, Intent::Parent) => {
                address = Path::new(path)
                    .parent()
                    .and_then(|p| p.to_str())
                    .context("No parent folder.")?
                    .into();
                check(&Reference::Folder(address.clone()))?;
                "Open the containing folder, not the file"
            }
            (Reference::Pdf { .. }, Intent::Open) => {
                check(&reference)?;
                address = reference.address()?;
                program = Some(pdf_browser().context("A standard Edge or Chrome installation is needed for page links. Try Open whole PDF instead.")?);
                "Ask the browser to show this PDF page"
            }
            (Reference::File(_), Intent::Open) | (Reference::Pdf { .. }, Intent::WholePdf) => {
                ensure!(
                    document(&address),
                    "This type cannot be opened directly. Use its containing folder."
                );
                check(&reference)?;
                "Open the document with its registered Windows app"
            }
            (Reference::Folder(_), Intent::Open) => {
                check(&reference)?;
                "Open the folder in Windows"
            }
            (Reference::Email(s), Intent::Open) if s.starts_with("mailto:") => {
                "Ask the Windows mail app to compose a draft · no message is sent by Link"
            }
            (Reference::Web(_) | Reference::Email(_), Intent::Open) => {
                "Open the link in your default browser"
            }
            _ => bail!("Unsupported open action for this reference."),
        };
        Ok(Self {
            reference,
            intent,
            description,
            program,
            address,
        })
    }

    pub fn send(self) -> Result<()> {
        let fresh = Self::prepare(self.reference.clone(), self.intent)?;
        ensure!(
            fresh == self,
            "The target changed. Review this request again."
        );
        if let Some(exe) = &self.program {
            Command::new(exe)
                .current_dir(exe.parent().context("Invalid browser install.")?)
                .arg(&self.address)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .context("Could not start the PDF browser.")?;
            Ok(())
        } else {
            associated(&self.address)
        }
    }
}

fn associated(address: &str) -> Result<()> {
    let wide = address.encode_utf16().chain([0]).collect::<Vec<_>>();
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_FLAG_NO_UI | SEE_MASK_NOASYNC,
        lpVerb: w!("open"),
        lpFile: wide.as_ptr(),
        nShow: SW_SHOWNORMAL,
        ..Default::default()
    };
    // Only the validated resource goes in lpFile. No command interpreter or parameter string.
    unsafe {
        ensure!(
            CoInitializeEx(null(), COINIT_APARTMENTTHREADED as u32) >= 0,
            "Couldn't initialize the Windows open action."
        );
        let outcome = if ShellExecuteExW(&mut info) != 0 {
            Ok(())
        } else {
            Err(io::Error::last_os_error())
        };
        CoUninitialize();
        outcome.context("Windows couldn't open the resource. Check that the appropriate default app is installed.")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn references_are_not_commands_even_if_their_file_exists() {
        for path in [
            r"C:\work\tool.exe",
            r"C:\work\memo.txt.lnk",
            r"C:\work\go.url",
            r"C:\work\script.ps1",
            r"C:\work\do.bat",
            r"C:\work\doc.docm",
            r"C:\work\page.html",
        ] {
            let r = Reference::File(path.into());
            assert!(open_label(&r).is_none());
            assert!(Plan::prepare(r, Intent::Open).is_err());
        }
        assert!(Plan::prepare(Reference::Web("file:///C:/bad".into()), Intent::Open).is_err());
        assert!(
            Plan::prepare(
                Reference::Email("mailto:a@b?subject=bad".into()),
                Intent::Open
            )
            .is_err()
        );
        assert!(Plan::prepare(Reference::Note, Intent::Parent).is_err());
    }

    #[test]
    fn checks_local_kind_and_previews_but_never_starts_a_program() {
        let root = std::env::current_dir()
            .unwrap()
            .join(format!(".link-local-test-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let file = root.join("notes & ideas.TXT");
        fs::write(&file, b"fixture").unwrap();
        let resource = dropped(file.clone()).unwrap();
        let plan = Plan::prepare(resource.clone(), Intent::Open).unwrap();
        assert_eq!(plan.address, file.to_str().unwrap());
        assert!(check(&Reference::Folder(plan.address.clone())).is_err());
        fs::remove_file(&file).unwrap();
        assert!(check(&resource).is_err());
        let parent = Plan::prepare(resource, Intent::Parent).unwrap();
        fs::remove_dir(&root).unwrap();
        assert_eq!(parent.address, root.to_str().unwrap());
    }
}
