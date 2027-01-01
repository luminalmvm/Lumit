//! File probing: the vital statistics shown in the Project panel and used to
//! configure decoders. Read-only; never decodes a frame.

use crate::sequence::MediaSource;
use crate::MediaError;
#[cfg(not(target_arch = "wasm32"))]
use rsmpeg::avformat::AVFormatContextInput;
#[cfg(not(target_arch = "wasm32"))]
use rsmpeg::avutil::AVDictionary;
#[cfg(not(target_arch = "wasm32"))]
use rsmpeg::ffi;
#[cfg(not(target_arch = "wasm32"))]
use std::ffi::{CStr, CString};

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct VideoInfo {
    pub width: u32,
    pub height: u32,
    /// Container-declared average rate, exact rational.
    pub fps_num: i32,
    pub fps_den: i32,
    pub codec: String,
}

impl VideoInfo {
    pub fn fps(&self) -> f64 {
        if self.fps_den == 0 {
            0.0
        } else {
            f64::from(self.fps_num) / f64::from(self.fps_den)
        }
    }
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct AudioInfo {
    pub sample_rate: i32,
    pub channels: i32,
    pub codec: String,
    /// What the file calls this stream, where it calls it anything: the
    /// track name a recorder was given, such as "Microphone".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// The stream's language as the file writes it (`eng`, `deu`), where it
    /// says one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct MediaProbe {
    pub duration_seconds: f64,
    pub container: String,
    pub video: Option<VideoInfo>,
    /// The file's first audio stream, which is the one a layer sounds unless
    /// it is told another.
    pub audio: Option<AudioInfo>,
    /// Every audio stream after the first, in the file's own order. Empty for
    /// nearly every file. A stream's place in [`Self::audio_streams`] is what
    /// `crate::audio::SoundSource` names it by.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub more_audio: Vec<AudioInfo>,
    /// The file's own start timecode, as it writes it (`01:00:00:00`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timecode: Option<String>,
}

impl MediaProbe {
    pub fn audio_streams(&self) -> impl Iterator<Item = &AudioInfo> {
        self.audio.iter().chain(&self.more_audio)
    }

    /// Whether this file carries a picture at all — a video stream, still image
    /// or otherwise. A music file answers false.
    #[must_use]
    pub fn has_picture(&self) -> bool {
        self.video.is_some()
    }

    /// Whether this file's picture actually **runs**: a video stream lasting
    /// more than a single frame.
    ///
    /// # In plain terms
    ///
    /// "Is this a video, or a still?" A still image probes with a video stream
    /// too — one frame of it — so the question cannot be whether the stream is
    /// there; it is whether the stream lasts. That is the distinction the
    /// Project panel needs to say *still* rather than infer sound from a
    /// picture no pixels wide, and the same one that decides whether dropping
    /// the file into a composition makes a Sequence layer to cut or a plain
    /// Footage layer (`add_footage_layer`).
    ///
    /// Both askers go through here so they cannot disagree — a panel calling a
    /// file a still while the timeline cut it as a clip is exactly the kind of
    /// split two copies of this rule would produce.
    ///
    /// Half a frame's slack, so a one-frame still cannot creep over the line on
    /// a rounded duration. Audio-only answers false. A container that declares
    /// no rate leaves no frame length to measure against, so the test falls
    /// back to "does it last at all" — which still calls a single still image
    /// (duration 0) a still, and still calls a stream that plays for a minute a
    /// video.
    #[must_use]
    pub fn runs_as_video(&self) -> bool {
        let Some(video) = self.video.as_ref() else {
            return false;
        };
        let fps = video.fps();
        let one_frame = if fps > 0.0 { 1.0 / fps } else { 0.0 };
        self.duration_seconds > one_frame * 1.5
    }
}

/// What a file says about how it should be read, for whoever is about to
/// say otherwise. Every answer is the file's own, before any interpretation.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct FileFacts {
    pub has_alpha: bool,
    /// Whether its samples are float, which reads as linear light.
    pub float: bool,
    /// The field order the file declares, `Off` when it says progressive or
    /// nothing.
    pub fields: crate::interpret::Fields,
    /// The pixel shape the file declares, as a fraction. 1/1 when it says
    /// square or nothing.
    pub pixel_aspect: (u32, u32),
}

#[cfg(not(target_arch = "wasm32"))]
fn timecode_tag(tags: Option<rsmpeg::avutil::AVDictionaryRef>) -> Option<String> {
    let tags = tags?;
    let entry = tags.get(c"timecode", None, 0)?;
    let value = entry.value().to_string_lossy().trim().to_string();
    (!value.is_empty()).then_some(value)
}

/// How a stand-in made smaller than its original starts its comment, which
/// goes on with the original's size: `lumit stand-in 3840x2160`.
pub const STAND_IN_TAG: &str = "lumit stand-in";

/// The size a smaller stand-in says its original is, which it is read at,
/// so a layer of it sits as the original's does.
///
/// The file came from someone else's machine, so the size is only believed
/// when it has the file's own shape and is no more than four times as big
/// each way, which is all a stand-in is ever made smaller by.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn stand_in_size(
    tags: Option<rsmpeg::avutil::AVDictionaryRef>,
    coded: (u32, u32),
) -> Option<(u32, u32)> {
    let tags = tags?;
    let entry = tags.get(c"comment", None, 0)?;
    let comment = entry.value().to_string_lossy();
    let (w, h) = comment.strip_prefix(STAND_IN_TAG)?.trim().split_once('x')?;
    let (w, h): (u32, u32) = (w.parse().ok()?, h.parse().ok()?);
    let (cw, ch) = coded;
    let within = |own: u32, coded: u32| own > coded && own <= coded * 4 + 8 && own <= 16384;
    let shape = |w: u32, h: u32| f64::from(w) / f64::from(h.max(1));
    let rows = f64::from(cw) / shape(w, h);
    let alike =
        (shape(w, h) / shape(cw, ch) - 1.0).abs() < 0.02 || (rows - f64::from(ch)).abs() < 3.0;
    (cw > 0 && ch > 0 && within(w, cw) && within(h, ch) && alike).then_some((w, h))
}

/// How the picture is turned to be shown: quarter turns clockwise, and
/// [`MIRRORED`] when it is mirrored left to right first. A phone writes this
/// beside its frames rather than into them. 0 for a file with none.
#[cfg(not(target_arch = "wasm32"))]
#[allow(unsafe_code)]
pub(crate) fn quarter_turns(par: &ffi::AVCodecParameters) -> u8 {
    // SAFETY: the side data array and its count are the stream's own, read
    // while the stream is open. A display matrix is nine 32-bit values, and
    // its size is checked before it is read as one.
    let (degrees, mirrored) = unsafe {
        let side = ffi::av_packet_side_data_get(
            par.coded_side_data,
            par.nb_coded_side_data,
            ffi::AV_PKT_DATA_DISPLAYMATRIX,
        );
        if side.is_null() || (*side).size < 9 * std::mem::size_of::<i32>() {
            return 0;
        }
        let matrix = (*side).data.cast::<i32>();
        let at = |i: usize| i64::from(matrix.add(i).read_unaligned());
        let mirrored =
            i128::from(at(0)) * i128::from(at(4)) < i128::from(at(1)) * i128::from(at(3));
        (ffi::av_display_rotation_get(matrix), mirrored)
    };
    if !degrees.is_finite() {
        return 0;
    }
    // FFmpeg answers anticlockwise, which is the turn the picture needs
    // taken back off.
    let turns = ((-degrees / 90.0).round() as i64).rem_euclid(4) as u8;
    if mirrored {
        (turns + 2) % 4 + MIRRORED
    } else {
        turns
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) const MIRRORED: u8 = 4;

pub fn facts(src: &MediaSource) -> Result<FileFacts, MediaError> {
    // Lumit's own readers hand back a picture with alpha and no more to say.
    if crate::reads_own(src) {
        return Ok(FileFacts {
            has_alpha: true,
            float: crate::exr::is_exr(src.on_disk()),
            pixel_aspect: (1, 1),
            ..FileFacts::default()
        });
    }
    file_facts(src)
}

/// The page reads a picture as the browser shows it, in square pixels.
#[cfg(target_arch = "wasm32")]
fn file_facts(src: &MediaSource) -> Result<FileFacts, MediaError> {
    crate::web::probe(src.on_disk()).ok_or_else(crate::no_ffmpeg)?;
    Ok(FileFacts {
        pixel_aspect: (1, 1),
        ..FileFacts::default()
    })
}

#[cfg(not(target_arch = "wasm32"))]
fn file_facts(src: &MediaSource) -> Result<FileFacts, MediaError> {
    let input = open(src, false)?;
    let mut out = FileFacts {
        pixel_aspect: (1, 1),
        ..FileFacts::default()
    };
    let own = crate::undated::picture(&input);
    for (at, stream) in input.streams().iter().enumerate() {
        let par = stream.codecpar();
        let picture =
            Some(at) == own && stream.disposition & ffi::AV_DISPOSITION_ATTACHED_PIC as i32 == 0;
        if !picture {
            continue;
        }
        out.has_alpha = pix_fmt_flag(par.format, ffi::AV_PIX_FMT_FLAG_ALPHA)
            || crate::alpha::beside_the_picture(src, stream);
        out.float = pix_fmt_flag(par.format, ffi::AV_PIX_FMT_FLAG_FLOAT);
        out.fields = match par.field_order {
            ffi::AV_FIELD_TT | ffi::AV_FIELD_TB => crate::interpret::Fields::Upper,
            ffi::AV_FIELD_BB | ffi::AV_FIELD_BT => crate::interpret::Fields::Lower,
            _ => crate::interpret::Fields::Off,
        };
        let shape = [stream.sample_aspect_ratio, par.sample_aspect_ratio]
            .into_iter()
            .find(|r| r.num > 0 && r.den > 0);
        if let Some(r) = shape {
            out.pixel_aspect = (r.num.unsigned_abs(), r.den.unsigned_abs());
        }
    }
    Ok(out)
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn shown_width(par: &rsmpeg::avcodec::AVCodecParameters) -> u32 {
    let width = u32::try_from(par.width).unwrap_or(0);
    if par.codec_id != ffi::AV_CODEC_ID_CFHD || par.coded_side_data.is_null() {
        return width;
    }
    // SAFETY: the side data belongs to `par`, which outlives the read, and its
    // size is checked before its bytes are looked at.
    #[allow(unsafe_code)]
    let right = unsafe {
        let crop = ffi::av_packet_side_data_get(
            par.coded_side_data,
            par.nb_coded_side_data,
            ffi::AV_PKT_DATA_FRAME_CROPPING,
        );
        if crop.is_null() || (*crop).size < 16 {
            return width;
        }
        (*crop).data.add(12).cast::<[u8; 4]>().read_unaligned()
    };
    match width.checked_sub(u32::from_le_bytes(right)) {
        Some(shown) if shown > 0 => shown,
        _ => width,
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn pix_fmt_flag(format: i32, flag: u32) -> bool {
    // SAFETY: `av_pix_fmt_desc_get` takes a format value and returns either a
    // pointer to a static descriptor libav owns for the lifetime of the
    // process, or null for a value it does not recognise, which the null
    // check handles. Nothing is allocated and nothing borrowed.
    #[allow(unsafe_code)]
    unsafe {
        let desc = ffi::av_pix_fmt_desc_get(format);
        !desc.is_null() && ((*desc).flags & u64::from(flag)) != 0
    }
}

#[cfg(not(target_arch = "wasm32"))]
// The enum is an `i32` where C enums are signed and a `u32` where they are
// not, so the cast is needed on some targets and flagged on the rest.
#[allow(clippy::unnecessary_cast)]
pub(crate) fn yuv_matrix(colorspace: ffi::AVColorSpace, height: i32) -> i32 {
    match colorspace {
        ffi::AVCOL_SPC_UNSPECIFIED if height >= 720 => ffi::SWS_CS_ITU709 as i32,
        ffi::AVCOL_SPC_UNSPECIFIED => ffi::SWS_CS_ITU601 as i32,
        stated => stated as i32,
    }
}

/// Point swscale at the YUV matrix a file states. Left alone it uses BT.601
/// whatever the file says, and HD video is BT.709. A file that states none is
/// read as players read it: BT.709 from 720 lines up, BT.601 below. Only the
/// matrix changes; the ranges swscale worked out stay as they were.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn use_yuv_matrix(
    sws: &mut rsmpeg::swscale::SwsContext,
    colorspace: ffi::AVColorSpace,
    height: i32,
    yuv_is_source: bool,
) {
    let cs = yuv_matrix(colorspace, height);
    // SAFETY: `as_mut_ptr` is the context this wrapper owns, already
    // initialised, with no scale running. The get call fills the six locals
    // from it; the coefficient table is a static libswscale owns, and the set
    // call copies what it is handed.
    #[allow(unsafe_code)]
    unsafe {
        let c = sws.as_mut_ptr();
        let (mut inv, mut table) = (std::ptr::null_mut(), std::ptr::null_mut());
        let (mut src_range, mut dst_range) = (0, 0);
        let (mut brightness, mut contrast, mut saturation) = (0, 0, 0);
        if ffi::sws_getColorspaceDetails(
            c,
            &mut inv,
            &mut src_range,
            &mut table,
            &mut dst_range,
            &mut brightness,
            &mut contrast,
            &mut saturation,
        ) < 0
        {
            return;
        }
        let coefficients = ffi::sws_getCoefficients(cs);
        let (inv, table) = if yuv_is_source {
            (coefficients, table.cast_const())
        } else {
            (inv.cast_const(), coefficients)
        };
        ffi::sws_setColorspaceDetails(
            c, inv, src_range, table, dst_range, brightness, contrast, saturation,
        );
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn codec_name(id: ffi::AVCodecID) -> String {
    // SAFETY: FFmpeg answers any id with a name of its own that is never freed.
    #[allow(unsafe_code)]
    let name = unsafe { CStr::from_ptr(ffi::avcodec_get_name(id)) };
    name.to_string_lossy().into_owned()
}

#[cfg(not(target_arch = "wasm32"))]
const READS: &CStr = c"\
    aac,ac3,ac4,adx,aiff,amr,amrnb,amrwb,ape,apng,apv,asf,asf_o,au,av1,avi,avs2,avs3,bink,binka,\
    bit,bmp_pipe,caf,cavsvideo,cine,cri_pipe,dds_pipe,dhav,dirac,dnxhd,dpx_pipe,dsf,dts,dtshd,dv,\
    eac3,evc,exr_pipe,filmstrip,fits,flac,flic,flv,g722,gif,gif_pipe,gsm,gxf,h261,h263,h264,hca,\
    hdr_pipe,hevc,ico,iff,image2,ivf,j2k_pipe,jpeg_pipe,jpegls_pipe,jpegxl_anim,jpegxl_pipe,\
    jpegxs_pipe,libopenmpt,live_flv,loas,lxf,m4v,matroska,mjpeg,mjpeg_2000,mlp,mov,mp3,mpc,mpc8,\
    mpeg,mpegts,mpegvideo,mxf,nut,nuv,obu,ogg,oma,pam_pipe,pbm_pipe,pcx_pipe,pfm_pipe,pgm_pipe,\
    pgx_pipe,phm_pipe,photocd_pipe,pictor_pipe,png_pipe,ppm_pipe,psd_pipe,qoa,qoi_pipe,r3d,rm,\
    roq,ser,sgi_pipe,shn,smk,sox,spdif,sunrast_pipe,swf,tak,thp,tiff_pipe,truehd,tta,usm,vc1,\
    vc1test,voc,vvc,w64,wav,webp_pipe,wsd,wtv,wv,xbm_pipe,xpm_pipe,xwd_pipe,xwma,yuv4mpegpipe";

#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn one_file() -> AVDictionary {
    AVDictionary::new(c"format_whitelist", READS, 0).set(c"protocol_whitelist", c"file", 0)
}

/// Open whatever `src` names: one media file, or the numbered run of stills one
/// file belongs to (`crate::sequence`). A sequence is handed to FFmpeg's
/// `image2` demuxer as a pattern, so from here down the two are the same thing
/// — a container with a video stream.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn open_input(src: &MediaSource) -> Result<AVFormatContextInput, MediaError> {
    open(src, true)
}

#[cfg(not(target_arch = "wasm32"))]
fn open(src: &MediaSource, sized: bool) -> Result<AVFormatContextInput, MediaError> {
    let src = checked_source(src)?;
    if let Some((run, fps)) = src.run() {
        return crate::sequence::open_run(&run, fps, sized);
    }
    let cpath = CString::new(src.on_disk().to_str().ok_or(MediaError::BadPath)?)
        .map_err(|_| MediaError::BadPath)?;
    match png_size(src.on_disk()).filter(|_| sized) {
        Some(size) => open_sized(&cpath, std::ptr::null(), Some(one_file()), size),
        None => {
            let mut options = Some(one_file());
            let input = AVFormatContextInput::builder().url(&cpath);
            let mut input = input.options(&mut options).open()?;
            if input.nb_streams == 0 {
                return Err(MediaError::NoStreams);
            }
            crate::undated::fill_in(&mut input);
            Ok(input)
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn png_size(path: &std::path::Path) -> Option<(i32, i32)> {
    let mut head = [0u8; 24];
    let png = path.extension()?.eq_ignore_ascii_case("png");
    let mut file = png.then(|| std::fs::File::open(path).ok()).flatten()?;
    std::io::Read::read_exact(&mut file, &mut head).ok()?;
    let word = |at: usize| Some(i32::from_be_bytes(head.get(at..at + 4)?.try_into().ok()?));
    let ihdr = head.starts_with(b"\x89PNG\r\n\x1a\n") && head.get(12..16) == Some(&b"IHDR"[..]);
    Some((word(16)?, word(20)?)).filter(|(w, h)| ihdr && *w > 0 && *h > 0)
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn open_unread(
    url: &std::ffi::CStr,
    format: *const ffi::AVInputFormat,
    options: Option<rsmpeg::avutil::AVDictionary>,
) -> Result<AVFormatContextInput, rsmpeg::error::RsmpegError> {
    let mut ctx = std::ptr::null_mut();
    let mut options = options.map_or(std::ptr::null_mut(), |o| o.into_raw().as_ptr());
    // SAFETY: libav allocates the context and frees it itself when the open fails; once open it is wrapped, so it closes on every way out.
    #[allow(unsafe_code)]
    unsafe {
        let opened = ffi::avformat_open_input(&mut ctx, url.as_ptr(), format, &mut options);
        ffi::av_dict_free(&mut options);
        let ctx = std::ptr::NonNull::new(ctx).filter(|_| opened >= 0);
        let ctx = ctx.ok_or(rsmpeg::error::RsmpegError::OpenInputError(opened))?;
        Ok(AVFormatContextInput::from_raw(ctx))
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn open_sized(
    url: &std::ffi::CStr,
    format: *const ffi::AVInputFormat,
    options: Option<rsmpeg::avutil::AVDictionary>,
    (width, height): (i32, i32),
) -> Result<AVFormatContextInput, MediaError> {
    let input = open_unread(url, format, options)?;
    // SAFETY: the context was opened above, nothing else holds it, and its streams are its own.
    #[allow(unsafe_code)]
    unsafe {
        let c = input.as_ptr().cast_mut();
        let name = std::ffi::CStr::from_ptr((*(*c).iformat).name);
        if name != c"png_pipe" && name != c"image2" {
            let found = ffi::avformat_find_stream_info(c, std::ptr::null_mut());
            return (found >= 0)
                .then_some(input)
                .ok_or(rsmpeg::error::RsmpegError::FindStreamInfoError(found).into());
        }
        for n in 0..(*c).nb_streams as usize {
            let stream = *(*c).streams.add(n);
            let par = (*stream).codecpar;
            if !par.is_null() && (*par).codec_type == ffi::AVMEDIA_TYPE_VIDEO {
                ((*par).width, (*par).height) = (width, height);
                if (*stream).duration > 0 {
                    let whole = ffi::AVRational {
                        num: 1,
                        den: ffi::AV_TIME_BASE as i32,
                    };
                    (*c).duration =
                        ffi::av_rescale_q((*stream).duration, (*stream).time_base, whole);
                }
            }
        }
        Ok(input)
    }
}

fn checked_source(src: &MediaSource) -> Result<std::borrow::Cow<'_, MediaSource>, MediaError> {
    use std::borrow::Cow;
    match lumit_core::connections::target(&src.path).ok_or(MediaError::BadPath)? {
        Cow::Borrowed(_) => Ok(Cow::Borrowed(src)),
        Cow::Owned(path) => Ok(Cow::Owned(MediaSource {
            path,
            ..src.clone()
        })),
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub fn movie_alpha(path: &std::path::Path) -> Option<crate::encode::image_alpha::ImageAlpha> {
    use crate::encode::image_alpha::ImageAlpha;
    let url = CString::new(path.to_str()?).ok()?;
    let options = one_file().set(c"export_xmp", c"1", 0);
    let input = open_unread(&url, std::ptr::null(), Some(options)).ok()?;
    let tags = input.metadata()?;
    let of = |key: &std::ffi::CStr| {
        let entry = tags.get(key, None, 0)?;
        Some(entry.value().to_str().ok()?.to_owned())
    };
    let tag = CString::new(ImageAlpha::TAG).ok()?;
    ImageAlpha::of_movie(of(&tag).as_deref(), of(c"xmp").as_deref())
}

pub fn probe(src: impl Into<MediaSource>) -> Result<MediaProbe, MediaError> {
    let src = src.into();
    Ok(probe_file(&src)?.interpreted(src.interpret))
}

impl MediaProbe {
    #[must_use]
    pub fn interpreted(mut self, interpret: crate::interpret::Interpretation) -> Self {
        // The picture's numbers are the source's as it is interpreted, the same
        // frames the index counts and the decoder hands back.
        let runs = self.runs_as_video();
        if let Some(video) = self.video.as_mut() {
            let native = (video.fps_num, video.fps_den);
            if runs {
                self.duration_seconds = interpret.duration(self.duration_seconds, native);
                (video.fps_num, video.fps_den) = interpret.fps(native);
            }
            video.width = interpret.width(video.width);
        }
        self
    }
}

pub fn probe_file(src: &MediaSource) -> Result<MediaProbe, MediaError> {
    let src = &*checked_source(src)?;
    // ffmpeg opens neither half of an Illustrator document.
    if crate::ai::is_ai(src.on_disk()) {
        let layer = src.source_layer;
        let artboard = layer.map_or(0, |l| l.artboard);
        return crate::ai::probe(src.on_disk(), artboard, layer.map(|l| (l.place, l.ai)));
    }
    if crate::psd::is_psd(src.on_disk())
        && (!cfg!(target_arch = "wasm32") || src.source_layer.is_some())
    {
        if let Ok(probe) = psd_header(src.on_disk()) {
            return Ok(probe);
        }
    }
    probe_container(src)
}

fn psd_header(path: &std::path::Path) -> Result<MediaProbe, MediaError> {
    let doc = crate::psd::open(path)?;
    Ok(MediaProbe {
        duration_seconds: 0.0,
        container: "psd_pipe".into(),
        video: Some(VideoInfo {
            width: doc.width,
            height: doc.height,
            fps_num: 25,
            fps_den: 1,
            codec: "psd".into(),
        }),
        audio: None,
        more_audio: Vec::new(),
        timecode: None,
    })
}

#[cfg(target_arch = "wasm32")]
pub(crate) fn probe_container(src: &MediaSource) -> Result<MediaProbe, MediaError> {
    if let Some(probe) = crate::web::probe(src.on_disk()) {
        return Ok(probe);
    }
    if !crate::web::reads_still(src.on_disk()) {
        return Err(crate::no_ffmpeg());
    }
    let still = crate::web::read_still(src.on_disk())?;
    Ok(MediaProbe {
        duration_seconds: 0.0,
        container: "still".into(),
        video: Some(VideoInfo {
            width: still.width,
            height: still.height,
            // What ffmpeg says of any other still.
            fps_num: 25,
            fps_den: 1,
            codec: "still".into(),
        }),
        audio: None,
        more_audio: Vec::new(),
        timecode: None,
    })
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn probe_container(src: &MediaSource) -> Result<MediaProbe, MediaError> {
    let mut input = crate::known::open(src)?;

    let mut duration_seconds = if input.duration > 0 {
        input.duration as f64 / f64::from(ffi::AV_TIME_BASE)
    } else {
        0.0
    };
    let container = input.iformat().name().to_string_lossy().into_owned();

    let mut video = None;
    let mut audio = None;
    let mut more_audio = Vec::new();
    let mut timecode = timecode_tag(input.metadata());
    let picture = crate::undated::picture(&input);
    for (at, stream) in input.streams().iter().enumerate() {
        // A timecode track says it on its own stream, a camera file often on
        // the picture's.
        if timecode.is_none() {
            timecode = timecode_tag(stream.metadata());
        }
        let par = stream.codecpar();
        match par.codec_type {
            t if t == ffi::AVMEDIA_TYPE_VIDEO && picture == Some(at) => {
                // Album artwork embedded in an audio file (mp3 / flac / m4a)
                // arrives as a video stream carrying the attached-picture
                // disposition — a single still, not footage. Treating it as
                // video sent the preview chasing motion frames that do not
                // exist: the failed decode job failed the whole comp frame,
                // wedging every comp holding the audio layer (tester report).
                // Skip it, and the file probes audio-only — the path that
                // needs no frame index and decodes nothing.
                if stream.disposition & ffi::AV_DISPOSITION_ATTACHED_PIC as i32 != 0 {
                    continue;
                }
                let rate = crate::undated::rate(&input, stream);
                let coded = (shown_width(&par), u32::try_from(par.height).unwrap_or(0));
                // A phone held upright is a picture on its side with a turn
                // beside it, and the decoder hands it back turned.
                let coded = if crate::exif::quarter_turns(src, &par) % 2 == 1 {
                    (coded.1, coded.0)
                } else {
                    coded
                };
                let (width, height) = stand_in_size(input.metadata(), coded).unwrap_or(coded);
                video = Some(VideoInfo {
                    width,
                    height,
                    fps_num: rate.num,
                    fps_den: rate.den,
                    codec: codec_name(par.codec_id),
                });
            }
            t if t == ffi::AVMEDIA_TYPE_AUDIO => {
                let tags = stream.metadata();
                let tag = |key: &std::ffi::CStr| {
                    let entry = tags.as_ref()?.get(key, None, 0)?;
                    let value = entry.value().to_string_lossy().trim().to_string();
                    (!value.is_empty()).then_some(value)
                };
                let info = AudioInfo {
                    sample_rate: par.sample_rate,
                    channels: par.ch_layout.nb_channels,
                    codec: codec_name(par.codec_id),
                    // Matroska calls a track's name its title and QuickTime
                    // and MP4 call it its name.
                    title: tag(c"title").or_else(|| tag(c"name")),
                    // `und` is the file saying it does not know.
                    language: tag(c"language").filter(|l| l != "und"),
                };
                if audio.is_none() {
                    audio = Some(info);
                } else if more_audio.len() + 1 < crate::audio::MAX_STREAMS {
                    more_audio.push(info);
                }
            }
            _ => {}
        }
    }

    if video.is_none() && audio.is_none() {
        return Err(MediaError::NoStreams);
    }
    // An EXR read a pass at a time is the size of its pass. ffmpeg says
    // nought for the ones it can't open.
    if let Some(video) = video.as_mut().filter(|_| crate::exr::reads_pass(src)) {
        if let Some((width, height)) = crate::exr::pass_size(src) {
            (video.width, video.height) = (width, height);
        }
    }
    if let Some(video) = video.as_mut().filter(|v| v.fps() <= 0.0) {
        let measured = crate::undated::measured_rate(&mut input);
        (video.fps_num, video.fps_den) = measured.unwrap_or((video.fps_num, video.fps_den));
        input = crate::known::open(src)?;
    }
    if let Some(counted) = crate::undated::counted_length(&mut input) {
        duration_seconds = counted;
    } else if let Some(ends) = crate::undated::from_the_picture(&mut input) {
        duration_seconds = ends;
    }
    Ok(MediaProbe {
        duration_seconds,
        container,
        video,
        audio,
        more_audio,
        timecode,
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use crate::index::tests_support::audio_with_cover;

    fn probe_of(
        duration_seconds: f64,
        video: Option<VideoInfo>,
        audio: Option<AudioInfo>,
    ) -> MediaProbe {
        MediaProbe {
            duration_seconds,
            container: "test".into(),
            video,
            audio,
            more_audio: Vec::new(),
            timecode: None,
        }
    }

    fn video(fps_num: i32, fps_den: i32, codec: &str) -> VideoInfo {
        VideoInfo {
            width: 1920,
            height: 1080,
            fps_num,
            fps_den,
            codec: codec.into(),
        }
    }

    /// **A still is a still, not a sound with no width**. The Project
    /// panel's second fact line asks the probe result what the file is, and it
    /// has to answer honestly for all three shapes of media — a still image
    /// probes with a video stream of exactly one frame, so the question is
    /// whether the picture *lasts*, never whether the stream is there.
    #[test]
    fn a_still_a_video_and_a_sound_are_told_apart() {
        let still = probe_of(0.0, Some(video(25, 1, "png")), None);
        assert!(still.has_picture(), "a still image carries a picture");
        assert!(!still.runs_as_video(), "one frame is not something to cut");

        let clip = probe_of(12.0, Some(video(30000, 1001, "h264")), Some(stereo()));
        assert!(clip.has_picture());
        assert!(clip.runs_as_video());

        let music = probe_of(180.0, None, Some(stereo()));
        assert!(
            !music.has_picture(),
            "sound is not a picture no pixels wide"
        );
        assert!(!music.runs_as_video());
    }

    fn stereo() -> AudioInfo {
        AudioInfo {
            sample_rate: 48_000,
            channels: 2,
            codec: "aac".into(),
            title: None,
            language: None,
        }
    }

    /// A file's audio streams are listed in the file's own order with what it
    /// calls them, which is the order a `SoundSource` counts them in.
    #[test]
    fn every_audio_stream_is_listed_with_its_name() {
        let dir = tempfile::tempdir().unwrap();
        let Some(file) = crate::index::tests_support::two_audio_streams(dir.path()) else {
            eprintln!("skipping: no ffmpeg CLI available for fixture generation");
            return;
        };
        let p = probe(&file).unwrap();
        let named: Vec<_> = p
            .audio_streams()
            .map(|a| (a.title.as_deref(), a.language.as_deref()))
            .collect();
        assert_eq!(
            named,
            [(Some("Game"), None), (Some("Microphone"), Some("eng"))]
        );
    }

    #[test]
    fn a_playlist_is_not_footage() {
        let dir = tempfile::tempdir().unwrap();
        let sound = [
            &b"RIFF\x34\x1f\0\0WAVEfmt \x10\0\0\0\x01\0\x01\0"[..],
            b"\x40\x1f\0\0\x80\x3e\0\0\x02\0\x10\0data\x10\x1f\0\0",
            &[0; 7952],
        ];
        std::fs::write(dir.path().join("a.wav"), sound.concat()).unwrap();
        let opens = |path: &std::path::Path| open_input(&MediaSource::file(path)).is_ok();
        assert!(opens(&dir.path().join("a.wav")));

        let list = dir.path().join("clip.mp4");
        std::fs::write(&list, "ffconcat version 1.0\nfile a.wav\n").unwrap();
        let url = CString::new(list.to_str().unwrap()).unwrap();
        assert!(
            AVFormatContextInput::open(&url).is_ok(),
            "a playlist of one sound"
        );
        assert!(!opens(&list));

        let names: Vec<&str> = READS.to_str().unwrap().split(',').collect();
        for other in ["avisynth", "concat", "dash", "hls", "imf", "sdp", "vobsub"] {
            assert!(!names.contains(&other), "{other}");
        }
        let known = rsmpeg::avformat::AVInputFormat::iterate();
        let known: Vec<_> = known.map(|format| format.name().to_owned()).collect();
        for name in [
            "mov", "matroska", "mpegts", "mxf", "wav", "png_pipe", "image2",
        ] {
            assert!(names.contains(&name), "{name}");
            let mut known = known.iter().filter_map(|known| known.to_str().ok());
            assert!(known.any(|known| known.split(',').any(|known| known == name)));
        }
    }

    #[test]
    fn a_photoshop_document_probes_from_its_header_as_ffmpeg_probes_it() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("art.psd");
        let layer = crate::psd::fixture::Layer::solid("a", [0, 0, 3, 4], [255, 0, 0, 255]);
        std::fs::write(&path, crate::psd::fixture::document(4, 3, 8, &[layer])).unwrap();
        let src = MediaSource::file(&path);
        let header = probe(src.clone()).unwrap();
        let ffmpeg = probe_container(&src).unwrap();
        assert_eq!(format!("{header:?}"), format!("{ffmpeg:?}"));

        let mut layer = src.clone();
        layer.source_layer = Some(Default::default());
        let index = crate::index::build_frame_index(layer).unwrap();
        let scanned = crate::index::build_frame_index(src).unwrap();
        assert_eq!(
            format!("{:?}", index.entries),
            format!("{:?}", scanned.entries)
        );
        assert_eq!(
            (index.timebase_num, index.timebase_den),
            (scanned.timebase_num, scanned.timebase_den)
        );
    }

    #[test]
    fn probe_audio_with_cover_art_is_audio_only() {
        let dir = tempfile::tempdir().unwrap();
        let Some(file) = audio_with_cover(dir.path()) else {
            eprintln!("skipping: no ffmpeg CLI available for fixture generation");
            return;
        };
        let p = probe(&file).unwrap();
        assert!(p.audio.is_some(), "the audio stream must survive");
        assert!(p.video.is_none(), "cover art must not probe as video");
    }
}
