//! Microsoft Cabinet files (MSZIP, LZX, stored) via the `cab` crate.
use super::*;

pub fn walk(path: &Path, want: &dyn Fn(&Entry) -> bool, visit: &mut Visit) -> Res<()> {
    let mut cab = ::cab::Cabinet::new(BufReader::new(open(path)?))?;
    let files: Vec<(String, u64, Option<i64>)> = cab
        .folder_entries()
        .flat_map(|f| f.file_entries())
        .map(|f| (f.name().to_string(), f.uncompressed_size() as u64, f.datetime().map(|d| d.assume_utc().unix_timestamp())))
        .collect();
    for (name, size, mtime) in files {
        let e = file_entry(crate::archive::clean_path(&name), size, None, mtime);
        if want(&e) {
            let mut r = cab.read_file(&name)?;
            visit(&e, Some(&mut r))?;
        } else {
            visit(&e, None)?;
        }
    }
    Ok(())
}
