pub mod graph {
    use crate::storage as pulse_ui;
    include!(r"..\..\..\src\graph.rs");
}
#[path = r"..\..\..\src\index.rs"]
pub mod index;
#[path = r"..\..\..\src\opening.rs"]
pub mod opening;
#[path = r"..\..\..\src\resource.rs"]
pub mod resource;

mod storage {
    use std::{
        fs,
        io::{self, Write},
        path::Path,
    };

    pub fn save(path: &Path, bytes: Vec<u8>) -> io::Result<()> {
        let pending = path.with_added_extension(format!("{}.pending", std::process::id()));
        let mut file = fs::File::create_new(&pending)?;
        let result = (|| {
            file.write_all(&bytes)?;
            file.sync_all()?;
            drop(file);
            fs::rename(&pending, path)
        })();
        if result.is_err() {
            let _ = fs::remove_file(pending);
        }
        result
    }
}
