//! Check only the declared results. The caller keeps extra exports, but they are not promises.

use glob::Pattern;
use std::collections::BTreeSet;
use std::fs::{self, File};
use std::io::{self, BufRead, BufReader};
use std::path::Path;

pub fn pattern(name: &str) -> Result<Pattern, String> {
    if matches!(name, "" | "." | "..") || name.contains(['/', '\\', ':']) || name.chars().any(char::is_control) {
        return Err(format!("Use a file name without a folder for the result {name}."));
    }
    Pattern::new(name).map_err(|error| format!("Check the file name {name}. {error}"))
}

/// Pass the results folder after collection, so a wildcard cannot match the script, an input or a log.
/// Every match has to pass, even when the same file is listed twice.
pub fn verify(folder: &Path, patterns: &[String]) -> Result<Vec<String>, String> {
    if patterns.is_empty() {
        return Err("No results were listed.".into());
    }
    let read_error = |error: io::Error| format!("Cannot list the results. {error}");
    let mut files = Vec::new();
    for entry in fs::read_dir(folder).map_err(read_error)? {
        let entry = entry.map_err(read_error)?;
        if !entry.file_type().map_err(read_error)?.is_dir()
            && let Ok(name) = entry.file_name().into_string()
        {
            files.push(name);
        }
    }
    let mut matched = BTreeSet::new();
    for request in patterns {
        let glob = pattern(request)?;
        let mut any = false;
        for name in &files {
            if glob.matches(name) {
                any = true;
                matched.insert(name.clone());
            }
        }
        if !any {
            return Err(format!("{request} was not written."));
        }
    }
    for name in &matched {
        check(&folder.join(name), name, true)?;
    }
    Ok(matched.into_iter().collect())
}

pub(super) fn check(path: &Path, name: &str, comsol: bool) -> Result<(), String> {
    let read_error = |error: io::Error| format!("Cannot read {name}. {error}");
    let file = super::worker::open_regular(path).map_err(read_error)?;
    if file.metadata().map_err(read_error)?.len() == 0 {
        return Err(format!("{name} is empty."));
    }
    // Python scripts can write labels, binary arrays and uniform images.
    if !comsol {
        return Ok(());
    }
    let file = BufReader::new(file);
    let extension = path.extension().and_then(|s| s.to_str()).unwrap_or_default().to_ascii_lowercase();
    if extension == "png" {
        if !picture(file).map_err(|error| format!("Cannot read the picture {name}. {error}"))? {
            return Err(format!("{name} is blank."));
        }
    } else if matches!(extension.as_str(), "csv" | "tsv" | "dat") && !has_numbers(file).map_err(read_error)? {
        return Err(format!("{name} holds no numbers."));
    }
    Ok(())
}

fn has_numbers(reader: impl BufRead) -> io::Result<bool> {
    for line in reader.split(b'\n') {
        let line = line?;
        let text = String::from_utf8_lossy(&line);
        let row = text.trim_start_matches('\u{feff}').trim_start();
        // COMSOL's header includes numbers such as the version and the date.
        if row.starts_with(['%', '#']) {
            continue;
        }
        if row.split([',', ';', '\t', ' ']).any(|value| {
            let value = value.trim().trim_matches('"');
            value.parse::<f64>().is_ok_and(f64::is_finite)
        }) {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Compare decoded pixels one row at a time. Changes hidden under zero alpha do not count.
fn picture(file: BufReader<File>) -> Result<bool, png::DecodingError> {
    let mut decoder = png::Decoder::new(file);
    decoder.set_transformations(png::Transformations::EXPAND);
    let mut reader = decoder.read_info()?;
    let (color, depth) = reader.output_color_type();
    let bytes = if depth == png::BitDepth::Sixteen { 2 } else { 1 };
    let stride = color.samples() * bytes;
    let alpha = matches!(color, png::ColorType::Rgba | png::ColorType::GrayscaleAlpha);
    let mut first = None;
    let mut varied = false;
    while let Some(row) = reader.next_row()? {
        if !varied {
            for pixel in row.data().chunks_exact(stride) {
                let visible = if alpha && pixel[stride - bytes..].iter().all(|v| *v == 0) { &[] } else { pixel };
                if first.get_or_insert_with(|| visible.to_vec()) != visible {
                    varied = true;
                    break;
                }
            }
        }
    }
    reader.finish()?;
    Ok(varied)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_file_in_a_pattern_is_checked_once() -> io::Result<()> {
        let temp = tempfile::tempdir()?;
        let folder = temp.path();
        let requests = ["mode-*.csv".into(), "mode-2.csv".into()];
        assert!(verify(folder, &requests).unwrap_err().contains("not written"));
        fs::write(folder.join("mode-1.csv"), "% Model, 2026\n% version, 6.4\nx,y\nNaN,inf\n")?;
        fs::write(folder.join("mode-2.csv"), "title;\"-3.2e-7\"\r\n")?;
        assert_eq!(verify(folder, &requests).unwrap_err(), "mode-1.csv holds no numbers.");
        fs::write(folder.join("mode-1.csv"), "")?;
        assert_eq!(verify(folder, &requests).unwrap_err(), "mode-1.csv is empty.");
        fs::write(folder.join("mode-1.csv"), "x,y\n1,2")?;
        fs::write(folder.join("extra.csv"), "")?;
        assert_eq!(verify(folder, &requests).unwrap(), ["mode-1.csv", "mode-2.csv"]);
        for name in ["", "../outside", "C:other", "here\\other", "..", "./mode-1.csv"] {
            assert!(pattern(name).is_err());
        }
        Ok(())
    }

    #[test]
    fn blank_transparent_and_truncated_pictures() -> Result<(), Box<dyn std::error::Error>> {
        let temp = tempfile::tempdir()?;
        let path = temp.path().join("tip.png");
        let check = |pixels: &[u8]| -> Result<_, Box<dyn std::error::Error>> {
            let mut encoder = png::Encoder::new(File::create(&path)?, 2, 1);
            encoder.set_color(png::ColorType::Rgba);
            encoder.write_header()?.write_image_data(pixels)?;
            Ok(verify(temp.path(), &["*.png".into()]))
        };
        assert!(check(&[255; 8])?.unwrap_err().contains("blank"));
        assert!(check(&[0, 0, 0, 0, 255, 0, 0, 0])?.unwrap_err().contains("blank"));
        assert!(check(&[0, 0, 0, 255, 255, 0, 0, 255])?.is_ok());
        let bytes = fs::read(&path)?;
        fs::write(path, &bytes[..bytes.len() - 8])?;
        assert!(verify(temp.path(), &["*.png".into()]).is_err());
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn never_follows_an_output_link() -> io::Result<()> {
        let temp = tempfile::tempdir()?;
        fs::write(temp.path().join("input"), "1")?;
        std::os::unix::fs::symlink("input", temp.path().join("result.csv"))?;
        assert!(verify(temp.path(), &["*.csv".into()]).unwrap_err().contains("regular file"));
        Ok(())
    }
}
