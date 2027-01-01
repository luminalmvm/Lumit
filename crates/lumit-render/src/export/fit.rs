use super::*;

const TRIES: usize = 3;

#[allow(clippy::too_many_arguments)]
pub(super) fn run(
    doc: &Arc<Document>,
    comp_id: Uuid,
    audio: &[AudioJob],
    path: &std::path::Path,
    spec: &ExportSpec,
    wrote: Vec<Result<f64, String>>,
    tx: &Sender<ExportEvent>,
    cancel: &AtomicBool,
) -> Result<Vec<out::File>, String> {
    let lead = ExportSpec {
        also: Vec::new(),
        ..spec.clone()
    };
    let beside = spec.also.iter().map(|also| outputs::spec_for(spec, also));
    let specs = std::iter::once(lead).chain(beside);
    let mut broke = false;
    let mut files: Vec<out::File> = Vec::new();
    for ((path, mut file), wrote) in outputs::paths(path, spec).zip(specs).zip(wrote) {
        let mut fit = |mut share: f64| {
            let Bitrate::MaxSize { bytes, mut aim } = file.bitrate else {
                return Ok(());
            };
            for _ in 0..TRIES {
                if share <= 1.0 {
                    break;
                }
                aim = (aim as f64 * 0.95 / share) as u64;
                file.bitrate = Bitrate::MaxSize { bytes, aim };
                let again = deliver::run(doc, comp_id, audio, &path, &file, tx, cancel, None);
                let again = again.inspect_err(|_| broke = true)?;
                share = again.into_iter().next().transpose()?.unwrap_or(0.0);
            }
            if share > 1.0 {
                return Err(options::too_small(bytes));
            }
            Ok(())
        };
        let fitted = wrote.and_then(&mut fit);
        if fitted.is_err() {
            let _ = std::fs::remove_file(&path);
        }
        files.push((path, fitted));
    }
    if broke && files.iter().all(|(_, wrote)| wrote.is_err()) {
        out::verdict(&files)?;
    }
    Ok(files)
}
