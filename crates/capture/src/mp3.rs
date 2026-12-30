#![expect(
    unsafe_code,
    reason = "Media Foundation, the part of Windows that knows MP3, has no safe wrapper"
)]

use recorder_words::{self as words, Message};
use std::ffi::c_void;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;

use recorder_core::file::{FileError, Mp3, Reader, Writer};
use recorder_core::sound::Channels;
use recorder_core::time::{Frames, SAMPLE_RATE};
use windows::Win32::Media::MediaFoundation::{
    IMFAttributes, IMFCollection, IMFMediaBuffer, IMFMediaType, IMFSample, IMFSinkWriter,
    IMFSourceReader, MF_MT_AUDIO_AVG_BYTES_PER_SECOND, MF_MT_AUDIO_BITS_PER_SAMPLE,
    MF_MT_AUDIO_BLOCK_ALIGNMENT, MF_MT_AUDIO_NUM_CHANNELS, MF_MT_AUDIO_SAMPLES_PER_SECOND,
    MF_MT_MAJOR_TYPE, MF_MT_SUBTYPE, MF_PD_DURATION, MF_SOURCE_READER_FIRST_AUDIO_STREAM,
    MF_SOURCE_READER_MEDIASOURCE, MF_SOURCE_READERF_ENDOFSTREAM, MF_VERSION, MFAudioFormat_MP3,
    MFAudioFormat_PCM, MFMediaType_Audio, MFSTARTUP_LITE, MFT_ENUM_FLAG_ALL,
};
use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
use windows::Win32::System::LibraryLoader::{
    GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW,
};
use windows::core::{GUID, HRESULT, Interface, PCSTR, PCWSTR, s, w};

/// Bits of a sample that this encoder takes. The files of a take have 24.
const DROPPED_BITS: u32 = 8;
const HNS_PER_SECOND: u64 = 10_000_000;

type Create = unsafe extern "system" fn(*mut *mut c_void) -> HRESULT;
type CreateBuffer = unsafe extern "system" fn(u32, *mut *mut c_void) -> HRESULT;
type WriterFromUrl =
    unsafe extern "system" fn(PCWSTR, *mut c_void, *mut c_void, *mut *mut c_void) -> HRESULT;
type ReaderFromUrl = unsafe extern "system" fn(PCWSTR, *mut c_void, *mut *mut c_void) -> HRESULT;
type ListTypes =
    unsafe extern "system" fn(*const GUID, u32, *mut c_void, *mut *mut c_void) -> HRESULT;

/// The functions are looked up while the app runs. An app that names them in its exe does not
/// even start on the editions of Windows that come without them.
#[derive(Clone, Copy)]
pub struct MediaFoundation {
    media_type: Create,
    sample: Create,
    buffer: CreateBuffer,
    writer: WriterFromUrl,
    reader: ReaderFromUrl,
    types: ListTypes,
}

/// Nothing when this PC cannot write MP3.
pub fn load() -> Option<MediaFoundation> {
    windows_core::init_mta().ok()?;
    // SAFETY: each function has the type that its documentation gives, the libraries stay
    // loaded because nothing frees them, and MFStartup is not called while Windows loads us.
    let all = unsafe {
        let library = |name| LoadLibraryExW(name, None, LOAD_LIBRARY_SEARCH_SYSTEM32).ok();
        let (platform, files, topology) = (
            library(w!("mfplat.dll"))?,
            library(w!("mfreadwrite.dll"))?,
            library(w!("mf.dll"))?,
        );
        let find = |library, name: PCSTR| GetProcAddress(library, name);
        type Plain = unsafe extern "system" fn() -> isize;
        let start: unsafe extern "system" fn(u32, u32) -> HRESULT =
            std::mem::transmute::<Plain, _>(find(platform, s!("MFStartup"))?);
        start(MF_VERSION, MFSTARTUP_LITE).ok().ok()?;
        MediaFoundation {
            media_type: std::mem::transmute::<Plain, Create>(find(
                platform,
                s!("MFCreateMediaType"),
            )?),
            sample: std::mem::transmute::<Plain, Create>(find(platform, s!("MFCreateSample"))?),
            buffer: std::mem::transmute::<Plain, CreateBuffer>(find(
                platform,
                s!("MFCreateMemoryBuffer"),
            )?),
            writer: std::mem::transmute::<Plain, WriterFromUrl>(find(
                files,
                s!("MFCreateSinkWriterFromURL"),
            )?),
            reader: std::mem::transmute::<Plain, ReaderFromUrl>(find(
                files,
                s!("MFCreateSourceReaderFromURL"),
            )?),
            types: std::mem::transmute::<Plain, ListTypes>(find(
                topology,
                s!("MFTranscodeGetAudioOutputAvailableTypes"),
            )?),
        }
    };
    all.best_type(Channels::Stereo).ok()?;
    Some(all)
}

fn failed(what: Message) -> impl Fn(windows::core::Error) -> FileError {
    move |error| FileError::Mp3(words::because(&what, error).into())
}

/// Takes the object that `make` puts into the place it is given.
fn made<T: Interface>(make: impl FnOnce(*mut *mut c_void) -> HRESULT) -> windows::core::Result<T> {
    let mut object = std::ptr::null_mut();
    make(&mut object).ok()?;
    // SAFETY: on success the functions above return an object of their own type, or null, and
    // hand over one reference to it.
    unsafe { (!object.is_null()).then(|| T::from_raw(object)) }
        .ok_or_else(windows::core::Error::empty)
}

fn wide(path: &Path) -> Vec<u16> {
    path.as_os_str().encode_wide().chain([0]).collect()
}

const fn kilobits(channels: Channels) -> u32 {
    match channels {
        Channels::Mono => 128,
        Channels::Stereo => 192,
    }
}

impl MediaFoundation {
    /// The encoder takes only the exact types it lists.
    fn best_type(&self, channels: Channels) -> windows::core::Result<IMFMediaType> {
        // SAFETY: every pointer outlives the call that gets it.
        unsafe {
            let flags = MFT_ENUM_FLAG_ALL.0.cast_unsigned();
            let all: IMFCollection =
                made(|out| (self.types)(&MFAudioFormat_MP3, flags, std::ptr::null_mut(), out))?;
            let count = channels.count() as u32;
            let limit = kilobits(channels) * 1_000 / 8;
            (0..all.GetElementCount()?)
                .filter_map(|n| all.GetElement(n).ok()?.cast::<IMFMediaType>().ok())
                .filter(|one| {
                    one.GetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND) == Ok(SAMPLE_RATE)
                        && one.GetUINT32(&MF_MT_AUDIO_NUM_CHANNELS) == Ok(count)
                })
                .filter_map(|one| {
                    let speed = one.GetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND).ok()?;
                    (speed <= limit).then_some((speed, one))
                })
                .max_by_key(|(speed, _)| *speed)
                .map(|(_, one)| one)
                .ok_or_else(windows::core::Error::empty)
        }
    }

    fn plain_type(&self, channels: Channels) -> windows::core::Result<IMFMediaType> {
        let frame = channels.count() as u32 * 2;
        // SAFETY: every pointer outlives the call that gets it.
        unsafe {
            let plain: IMFMediaType = made(|out| (self.media_type)(out))?;
            plain.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?;
            plain.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_PCM)?;
            for (key, value) in [
                (MF_MT_AUDIO_BITS_PER_SAMPLE, 16),
                (MF_MT_AUDIO_NUM_CHANNELS, channels.count() as u32),
                (MF_MT_AUDIO_SAMPLES_PER_SECOND, SAMPLE_RATE),
                (MF_MT_AUDIO_BLOCK_ALIGNMENT, frame),
                (MF_MT_AUDIO_AVG_BYTES_PER_SECOND, frame * SAMPLE_RATE),
            ] {
                plain.SetUINT32(&key, value)?;
            }
            Ok(plain)
        }
    }

    fn create(&self, path: &Path, channels: Channels) -> windows::core::Result<Encoder> {
        let null = std::ptr::null_mut();
        let path = wide(path);
        // SAFETY: `path` ends with a zero, and every pointer outlives the call that gets it.
        unsafe {
            let writer: IMFSinkWriter =
                made(|out| (self.writer)(PCWSTR(path.as_ptr()), null, null, out))?;
            let stream = writer.AddStream(&self.best_type(channels)?)?;
            writer.SetInputMediaType(
                stream,
                &self.plain_type(channels)?,
                None::<&IMFAttributes>,
            )?;
            writer.BeginWriting()?;
            Ok(Encoder {
                windows: *self,
                writer,
                stream,
                channels,
                written: 0,
            })
        }
    }

    fn open(&self, path: &Path) -> windows::core::Result<Decoder> {
        let path = wide(path);
        let audio = MF_SOURCE_READER_FIRST_AUDIO_STREAM.0.cast_unsigned();
        let whole = MF_SOURCE_READER_MEDIASOURCE.0.cast_unsigned();
        // SAFETY: `path` ends with a zero, and every pointer outlives the call that gets it.
        unsafe {
            let reader: IMFSourceReader =
                made(|out| (self.reader)(PCWSTR(path.as_ptr()), std::ptr::null_mut(), out))?;
            let native = reader.GetNativeMediaType(audio, 0)?;
            let channels = match native.GetUINT32(&MF_MT_AUDIO_NUM_CHANNELS)? {
                1 => Channels::Mono,
                _ => Channels::Stereo,
            };
            reader.SetCurrentMediaType(audio, None, &self.plain_type(channels)?)?;
            let length = reader.GetPresentationAttribute(whole, &MF_PD_DURATION)?;
            let length = u64::try_from(&length)?;
            Ok(Decoder {
                reader,
                stream: audio,
                channels,
                length: Frames::new(length * u64::from(SAMPLE_RATE) / HNS_PER_SECOND),
                ready: Vec::new(),
                at: 0,
                wanted: None,
                at_end: false,
            })
        }
    }
}

fn hns(frames: u64) -> i64 {
    i64::try_from(frames * HNS_PER_SECOND / u64::from(SAMPLE_RATE)).unwrap_or(i64::MAX)
}

impl Mp3 for MediaFoundation {
    fn create(&self, path: &Path, channels: Channels) -> Result<Box<dyn Writer>, FileError> {
        let what = words::CANNOT_MAKE_FILE;
        windows_core::init_mta()
            .map_err(|error| FileError::Mp3(words::because(&what, error).into()))?;
        let encoder = MediaFoundation::create(self, path, channels).map_err(failed(what))?;
        Ok(Box::new(encoder))
    }

    fn open(&self, path: &Path) -> Result<Box<dyn Reader>, FileError> {
        let what = words::NO_MP3;
        windows_core::init_mta()
            .map_err(|error| FileError::Mp3(words::because(&what, error).into()))?;
        let decoder = MediaFoundation::open(self, path).map_err(failed(what))?;
        Ok(Box::new(decoder))
    }
}

struct Encoder {
    windows: MediaFoundation,
    writer: IMFSinkWriter,
    stream: u32,
    channels: Channels,
    written: u64,
}

impl Encoder {
    fn send(&mut self, samples: &[i32]) -> windows::core::Result<()> {
        let bytes: Vec<u8> = samples
            .iter()
            .map(|sample| {
                let rounded = sample.saturating_add(1 << (DROPPED_BITS - 1)) >> DROPPED_BITS;
                rounded.clamp(i32::from(i16::MIN), i32::from(i16::MAX)) as i16
            })
            .flat_map(i16::to_le_bytes)
            .collect();
        let size = u32::try_from(bytes.len())?;
        let frames = (samples.len() / self.channels.count()) as u64;
        // SAFETY: the buffer is `size` bytes long, and is not touched after Unlock.
        unsafe {
            let buffer: IMFMediaBuffer = made(|out| (self.windows.buffer)(size, out))?;
            let mut place = std::ptr::null_mut();
            buffer.Lock(&mut place, None, None)?;
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), place, bytes.len());
            buffer.Unlock()?;
            buffer.SetCurrentLength(size)?;
            let sample: IMFSample = made(|out| (self.windows.sample)(out))?;
            sample.AddBuffer(&buffer)?;
            sample.SetSampleTime(hns(self.written))?;
            sample.SetSampleDuration(hns(frames))?;
            self.writer.WriteSample(self.stream, &sample)?;
        }
        self.written += frames;
        Ok(())
    }
}

impl Writer for Encoder {
    fn write(&mut self, samples: &[i32]) -> Result<(), FileError> {
        self.send(samples).map_err(failed(words::CANNOT_WRITE_FILE))
    }

    fn finish(self: Box<Self>) -> Result<(), FileError> {
        // SAFETY: takes no pointers.
        unsafe { self.writer.Finalize() }.map_err(failed(words::CANNOT_WRITE_FILE))
    }
}

struct Decoder {
    reader: IMFSourceReader,
    stream: u32,
    channels: Channels,
    length: Frames,
    ready: Vec<i32>,
    /// How many of `ready` were handed out.
    at: usize,
    /// The place a seek asked for. The file can only be entered near it.
    wanted: Option<Frames>,
    at_end: bool,
}

impl Decoder {
    fn next(&mut self) -> windows::core::Result<()> {
        self.ready.clear();
        self.at = 0;
        let (mut flags, mut time, mut sample) = (0, 0, None);
        // SAFETY: every pointer outlives the call that gets it, and the bytes are copied
        // before Unlock.
        unsafe {
            self.reader.ReadSample(
                self.stream,
                0,
                None,
                Some(&mut flags),
                Some(&mut time),
                Some(&mut sample),
            )?;
            self.at_end = flags & MF_SOURCE_READERF_ENDOFSTREAM.0.cast_unsigned() != 0;
            let Some(sample) = sample else {
                return Ok(());
            };
            let buffer = sample.ConvertToContiguousBuffer()?;
            let (mut place, mut size) = (std::ptr::null_mut(), 0);
            buffer.Lock(&mut place, None, Some(&mut size))?;
            let (pairs, _) = std::slice::from_raw_parts(place, size as usize).as_chunks::<2>();
            self.ready.extend(
                pairs
                    .iter()
                    .map(|pair| i32::from(i16::from_le_bytes(*pair)) << DROPPED_BITS),
            );
            buffer.Unlock()?;
        }
        if let Some(wanted) = self.wanted.take() {
            let start = u64::try_from(time).unwrap_or(0) * u64::from(SAMPLE_RATE) / HNS_PER_SECOND;
            let early = usize::try_from(wanted.get().saturating_sub(start)).unwrap_or(usize::MAX);
            let early = early.saturating_mul(self.channels.count());
            if early >= self.ready.len() {
                self.wanted = Some(wanted);
                self.at = self.ready.len();
            } else {
                self.at = early;
            }
        }
        Ok(())
    }
}

impl Reader for Decoder {
    fn channels(&self) -> Channels {
        self.channels
    }

    fn length(&self) -> Frames {
        self.length
    }

    fn read(&mut self, frames: usize, out: &mut Vec<i32>) -> Result<(), FileError> {
        let mut missing = frames * self.channels.count();
        while missing > 0 {
            if self.at == self.ready.len() {
                if self.at_end {
                    break;
                }
                self.next().map_err(failed(words::NO_MP3))?;
                continue;
            }
            let before = out.len();
            out.extend(self.ready.iter().skip(self.at).take(missing));
            let count = out.len() - before;
            self.at += count;
            missing -= count;
        }
        Ok(())
    }

    fn seek(&mut self, to: Frames) -> Result<(), FileError> {
        self.ready.clear();
        (self.at, self.at_end, self.wanted) = (0, false, Some(to));
        let place = PROPVARIANT::from(hns(to.get().min(self.length.get())));
        // SAFETY: both pointers outlive the call. An empty GUID means 100 ns units.
        unsafe { self.reader.SetCurrentPosition(&GUID::zeroed(), &place) }
            .map_err(failed(words::NO_MP3))
    }
}
