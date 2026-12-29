use super::*;

const TRIES: usize = 3;

#[allow(clippy::too_many_arguments)]
pub(super) fn run(
    doc: &Arc<Document>,
    comp_id: Uuid,
    audio: &[AudioJob],
    path: &std::path::Path,
    spec: &ExportSpec,
    shares: Vec<f64>,
    tx: &Sender<ExportEvent>,
    cancel: &AtomicBool,
) -> Result<(), String> {
    let lead = ExportSpec {
        also: Vec::new(),
        ..spec.clone()
    };
    let beside = spec
        .also
        .iter()
        .map(|also| (outputs::path_for(path, also), outputs::spec_for(spec, also)));
    let files = std::iter::once((path.to_path_buf(), lead)).chain(beside);
    for ((path, mut file), mut share) in files.zip(shares) {
        let Bitrate::MaxSize { bytes, mut aim } = file.bitrate else {
            continue;
        };
        for _ in 0..TRIES {
            if share <= 1.0 {
                break;
            }
            aim = (aim as f64 * 0.95 / share) as u64;
            file.bitrate = Bitrate::MaxSize { bytes, aim };
            let shares = deliver::run(
                doc,
                comp_id,
                audio,
                &path,
                &file,
                tx,
                cancel,
                &AtomicBool::new(false),
                &mut Vec::new(),
                None,
            )?;
            share = shares.first().copied().unwrap_or(0.0);
        }
        if share > 1.0 {
            return Err(options::too_small(bytes));
        }
    }
    Ok(())
}
