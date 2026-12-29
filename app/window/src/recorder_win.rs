//! Windows-native built-in gameplay capture backend (`ADR-0007`).
//!
//! Uses Windows Graphics Capture (`WGC`), D3D11 `ID3D11VideoProcessor` (mod-16 letterboxed NV12
//! with idle frame repeat), Media Foundation `IMFSinkWriter` (`MF_TRANSCODE_CONTAINERTYPE = MPEG4`,
//! `IMFDXGIDeviceManager` HW H.264 with automatic software H.264 MFT fallback), and WASAPI Process
//! Loopback (`GameOnly` with explicit `WAVEFORMATEX`, pre-frame-0 drop, `System` loopback fallback,
//! and disconnect silence fill). Zero DLL injection into `Wow.exe`.

use crate::{
    paths::{RecordingAudioMode, RecordingPreset},
    recorder::{
        CaptureBackend, CaptureCapability, CaptureConfig, CaptureError, CaptureHealth,
        CaptureResult, CaptureSession, CaptureSink, DiskSpaceProbe, TargetWindow, WindowFinder,
    },
};
use std::{
    ffi::OsStr,
    mem::ManuallyDrop,
    os::windows::ffi::OsStrExt,
    path::{Path, PathBuf},
    sync::{
        Arc, Condvar, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, Sender},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use windows::{
    Foundation::Metadata::ApiInformation,
    Graphics::{
        Capture::{
            Direct3D11CaptureFramePool, GraphicsCaptureAccess, GraphicsCaptureAccessKind,
            GraphicsCaptureItem, GraphicsCaptureSession,
        },
        DirectX::{Direct3D11::IDirect3DDevice, DirectXPixelFormat},
        SizeInt32,
    },
    Win32::{
        Foundation::{CloseHandle, E_FAIL, HWND, LPARAM, POINT, RECT, STILL_ACTIVE},
        Graphics::{
            Direct3D::{D3D_DRIVER_TYPE_HARDWARE, D3D_FEATURE_LEVEL_11_0},
            Direct3D11::{
                D3D11_BIND_RENDER_TARGET, D3D11_BIND_SHADER_RESOURCE, D3D11_CPU_ACCESS_READ,
                D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_MAP_READ, D3D11_MAPPED_SUBRESOURCE,
                D3D11_SDK_VERSION, D3D11_TEX2D_VPIV, D3D11_TEX2D_VPOV, D3D11_TEXTURE2D_DESC,
                D3D11_USAGE_DEFAULT, D3D11_USAGE_STAGING, D3D11_VIDEO_COLOR,
                D3D11_VIDEO_COLOR_RGBA, D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE,
                D3D11_VIDEO_PROCESSOR_CONTENT_DESC, D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC,
                D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC_0, D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC,
                D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC_0, D3D11_VIDEO_PROCESSOR_STREAM,
                D3D11_VIDEO_USAGE_PLAYBACK_NORMAL, D3D11_VPIV_DIMENSION_TEXTURE2D,
                D3D11_VPOV_DIMENSION_TEXTURE2D, D3D11CreateDevice, ID3D11Device,
                ID3D11DeviceContext, ID3D11Multithread, ID3D11Texture2D, ID3D11VideoContext,
                ID3D11VideoDevice, ID3D11VideoProcessor, ID3D11VideoProcessorEnumerator,
                ID3D11VideoProcessorOutputView,
            },
            Dxgi::{
                Common::{DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_FORMAT_NV12, DXGI_SAMPLE_DESC},
                CreateDXGIFactory1, IDXGIDevice, IDXGIFactory1,
            },
            Gdi::{HMONITOR, MONITOR_DEFAULTTOPRIMARY, MonitorFromPoint, MonitorFromWindow},
        },
        Media::{
            Audio::{
                AUDCLNT_E_DEVICE_INVALIDATED, AUDCLNT_SHAREMODE_SHARED,
                AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM, AUDCLNT_STREAMFLAGS_LOOPBACK,
                AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY, AUDIOCLIENT_ACTIVATION_PARAMS,
                AUDIOCLIENT_ACTIVATION_PARAMS_0, AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK,
                AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS, ActivateAudioInterfaceAsync,
                IActivateAudioInterfaceAsyncOperation, IActivateAudioInterfaceCompletionHandler,
                IActivateAudioInterfaceCompletionHandler_Impl, IAudioCaptureClient, IAudioClient,
                IMMDeviceEnumerator, MMDeviceEnumerator,
                PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE,
                VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK, WAVE_FORMAT_PCM, WAVEFORMATEX, eConsole,
                eRender,
            },
            MediaFoundation::{
                IMFActivate, IMFAttributes, IMFDXGIDeviceManager, IMFMediaType, IMFSinkWriter,
                MF_LOW_LATENCY, MF_MT_ALL_SAMPLES_INDEPENDENT, MF_MT_AUDIO_AVG_BYTES_PER_SECOND,
                MF_MT_AUDIO_BITS_PER_SAMPLE, MF_MT_AUDIO_BLOCK_ALIGNMENT, MF_MT_AUDIO_NUM_CHANNELS,
                MF_MT_AUDIO_SAMPLES_PER_SECOND, MF_MT_AVG_BITRATE, MF_MT_FRAME_RATE,
                MF_MT_FRAME_SIZE, MF_MT_INTERLACE_MODE, MF_MT_MAJOR_TYPE,
                MF_MT_MAX_KEYFRAME_SPACING, MF_MT_MPEG2_PROFILE, MF_MT_PIXEL_ASPECT_RATIO,
                MF_MT_SUBTYPE, MF_MT_VIDEO_NOMINAL_RANGE, MF_MT_YUV_MATRIX,
                MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS, MF_SINK_WRITER_D3D_MANAGER,
                MF_TRANSCODE_CONTAINERTYPE, MF_VERSION, MFAudioFormat_AAC, MFAudioFormat_PCM,
                MFCreateAttributes, MFCreateDXGIDeviceManager, MFCreateDXGISurfaceBuffer,
                MFCreateMediaType, MFCreateMemoryBuffer, MFCreateSample, MFCreateSinkWriterFromURL,
                MFMediaType_Audio, MFMediaType_Video, MFNominalRange_16_235, MFSTARTUP_NOSOCKET,
                MFShutdown, MFStartup, MFT_CATEGORY_VIDEO_ENCODER, MFT_ENUM_FLAG_HARDWARE,
                MFT_ENUM_FLAG_SORTANDFILTER, MFT_REGISTER_TYPE_INFO, MFTEnumEx,
                MFTranscodeContainerType_MPEG4, MFVideoFormat_H264, MFVideoFormat_NV12,
                MFVideoInterlace_Progressive, MFVideoTransferMatrix_BT709, eAVEncH264VProfile_Main,
            },
        },
        Storage::FileSystem::GetDiskFreeSpaceExW,
        System::{
            Com::{
                BLOB, CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
                CoTaskMemFree, CoUninitialize,
                StructuredStorage::{
                    PROPVARIANT, PROPVARIANT_0, PROPVARIANT_0_0, PROPVARIANT_0_0_0,
                },
            },
            Performance::{QueryPerformanceCounter, QueryPerformanceFrequency},
            Threading::{
                GetExitCodeProcess, OpenProcess, PROCESS_NAME_WIN32,
                PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
            },
            Variant::VT_BLOB,
            WinRT::{
                Direct3D11::{CreateDirect3D11DeviceFromDXGIDevice, IDirect3DDxgiInterfaceAccess},
                Graphics::Capture::IGraphicsCaptureItemInterop,
            },
        },
        UI::{
            Shell::{FOLDERID_Videos, KNOWN_FOLDER_FLAG, SHGetKnownFolderPath},
            WindowsAndMessaging::{
                EnumWindows, GetWindowTextLengthW, GetWindowTextW, GetWindowThreadProcessId,
                IsWindowVisible,
            },
        },
    },
};
use windows_core::{BOOL, GUID, HSTRING, Interface, PCWSTR, PWSTR, Ref, implement};

const AUDIO_SAMPLE_RATE: u32 = 48_000;
const AUDIO_CHANNELS: u16 = 2;
const AUDIO_BITS_PER_SAMPLE: u16 = 16;
const AUDIO_BLOCK_ALIGN: u16 = AUDIO_CHANNELS * (AUDIO_BITS_PER_SAMPLE / 8);
const AUDIO_AVG_BYTES_PER_SEC: u32 = AUDIO_SAMPLE_RATE * (AUDIO_BLOCK_ALIGN as u32);
const AUDIO_AAC_BITRATE_BYTES_PER_SEC: u32 = 20_000; // 160 kbps
const AUDIO_SILENCE_CHUNK_MS: u64 = 20;
const AUDIO_SILENCE_FRAMES: usize =
    (AUDIO_SAMPLE_RATE as usize) * (AUDIO_SILENCE_CHUNK_MS as usize) / 1000;

/// Resolve the Windows user's Videos known folder via `SHGetKnownFolderPath` (`C2`).
pub fn videos_folder() -> Option<PathBuf> {
    // SAFETY: `FOLDERID_Videos` is a valid static KNOWNFOLDERID, `SHGetKnownFolderPath` allocates
    // a wide string with `CoTaskMemAlloc`, and we immediately copy and free it with `CoTaskMemFree`.
    unsafe {
        let pwstr: PWSTR =
            SHGetKnownFolderPath(&FOLDERID_Videos, KNOWN_FOLDER_FLAG(0), None).ok()?;
        let s = pwstr.to_string().ok();
        CoTaskMemFree(Some(pwstr.as_ptr().cast()));
        s.filter(|p| !p.is_empty()).map(PathBuf::from)
    }
}

/// Windows implementation of `WindowFinder` discovering `Wow.exe` top-level windows without injection.
pub struct WinWindowFinder;

impl WindowFinder for WinWindowFinder {
    fn find_wow_window(&self) -> Option<TargetWindow> {
        let mut found: Option<TargetWindow> = None;
        let ptr = &mut found as *mut Option<TargetWindow>;

        // SAFETY: `EnumWindows` synchronously invokes `enum_wow_windows_cb` on the current thread
        // before returning, so `ptr` remains valid for the entire callback lifetime.
        unsafe {
            let _ = EnumWindows(Some(enum_wow_windows_cb), LPARAM(ptr as isize));
        }
        found
    }

    fn is_pid_alive(&self, pid: u32) -> bool {
        if pid == 0 {
            return false;
        }
        // SAFETY: `OpenProcess` with `PROCESS_QUERY_LIMITED_INFORMATION` is read-only and we
        // close the returned handle immediately after querying its exit code.
        unsafe {
            let Ok(handle) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
                return false;
            };
            let mut exit_code = 0u32;
            let ok = GetExitCodeProcess(handle, &mut exit_code).is_ok();
            let _ = CloseHandle(handle);
            ok && exit_code == STILL_ACTIVE.0 as u32
        }
    }
}

unsafe extern "system" fn enum_wow_windows_cb(hwnd: HWND, lparam: LPARAM) -> BOOL {
    // SAFETY: `lparam` points to `Option<TargetWindow>` owned by `find_wow_window` on the current thread.
    let out = unsafe { &mut *(lparam.0 as *mut Option<TargetWindow>) };
    if out.is_some() {
        return BOOL(0);
    }

    // SAFETY: Standard Win32 window queries on an enumerated HWND.
    unsafe {
        if !IsWindowVisible(hwnd).as_bool() {
            return BOOL(1);
        }
        let mut pid = 0u32;
        let _ = GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if pid == 0 {
            return BOOL(1);
        }
        if !process_is_wow_exe(pid) {
            return BOOL(1);
        }
        let title_len = GetWindowTextLengthW(hwnd);
        let mut title_buf = vec![0u16; (title_len.max(0) as usize) + 1];
        let copied = GetWindowTextW(hwnd, &mut title_buf);
        let title = String::from_utf16_lossy(&title_buf[..copied.max(0) as usize]);
        let monitor = MonitorFromWindow(hwnd, MONITOR_DEFAULTTOPRIMARY);
        *out = Some(TargetWindow {
            hwnd: hwnd.0 as isize,
            pid,
            title,
            fallback_monitor: monitor.0 as isize,
        });
    }
    BOOL(0)
}

fn process_is_wow_exe(pid: u32) -> bool {
    // SAFETY: Read-only `PROCESS_QUERY_LIMITED_INFORMATION` query with closed handle.
    unsafe {
        let Ok(handle) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
            return false;
        };
        let mut buf = vec![0u16; 1024];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(
            handle,
            PROCESS_NAME_WIN32,
            PWSTR(buf.as_mut_ptr()),
            &mut len,
        )
        .is_ok();
        let _ = CloseHandle(handle);
        if !ok || len == 0 {
            return false;
        }
        let full = String::from_utf16_lossy(&buf[..len as usize]);
        Path::new(&full)
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|name| name.eq_ignore_ascii_case("Wow.exe"))
    }
}

/// Windows implementation of `DiskSpaceProbe` using `GetDiskFreeSpaceExW`.
pub struct WinDiskSpaceProbe;

impl DiskSpaceProbe for WinDiskSpaceProbe {
    fn free_bytes(&self, path: &Path) -> Option<u64> {
        // Walk up to nearest existing directory if the target folder hasn't been created yet.
        let mut cur = path;
        while !cur.exists() {
            cur = cur.parent()?;
        }
        let wide = to_wide_null(cur.as_os_str());
        let mut free_available = 0u64;
        // SAFETY: `wide` is null-terminated UTF-16 and `free_available` is a valid stack pointer.
        unsafe {
            GetDiskFreeSpaceExW(PCWSTR(wide.as_ptr()), Some(&mut free_available), None, None)
                .ok()?;
        }
        Some(free_available)
    }
}

/// Windows native WGC + D3D11 VideoProcessor + Media Foundation H.264 + WASAPI capture backend.
pub struct WinNativeCaptureBackend;

impl CaptureBackend for WinNativeCaptureBackend {
    fn capability(&self) -> CaptureCapability {
        if !GraphicsCaptureSession::IsSupported().unwrap_or(false) {
            return CaptureCapability::UnsupportedPlatform(
                "Windows Graphics Capture requires Windows 10 1903 or newer.".to_string(),
            );
        }

        let adapter = primary_dxgi_adapter_name().unwrap_or_else(|| "Windows GPU".to_string());
        if has_hardware_h264_encoder() {
            CaptureCapability::Hardware { adapter }
        } else {
            CaptureCapability::SoftwareFallback {
                reason: format!(
                    "No hardware H.264 encoder detected on {adapter}; using software H.264."
                ),
            }
        }
    }

    fn start(
        &self,
        config: CaptureConfig,
        sink: CaptureSink,
    ) -> Result<Box<dyn CaptureSession>, CaptureError> {
        let stop_flag = Arc::new(AtomicBool::new(false));
        let abort_flag = Arc::new(AtomicBool::new(false));
        let health = Arc::new(Mutex::new(CaptureHealth::Healthy));

        let (ready_tx, ready_rx) = mpsc::channel::<Result<(), CaptureError>>();
        let (result_tx, result_rx) = mpsc::channel::<Result<CaptureResult, CaptureError>>();

        let stop_clone = Arc::clone(&stop_flag);
        let abort_clone = Arc::clone(&abort_flag);
        let health_clone = Arc::clone(&health);

        let mux_handle = thread::Builder::new()
            .name("rec-mux".to_string())
            .spawn(move || {
                run_mux_thread(
                    config,
                    sink,
                    stop_clone,
                    abort_clone,
                    health_clone,
                    ready_tx,
                    result_tx,
                );
            })
            .map_err(|e| CaptureError(format!("failed to spawn rec-mux thread: {e}")))?;

        match ready_rx.recv_timeout(Duration::from_secs(10)) {
            Ok(Ok(())) => Ok(Box::new(WinNativeCaptureSession {
                stop_flag,
                abort_flag,
                health,
                result_rx,
                mux_handle: Some(mux_handle),
            })),
            Ok(Err(e)) => {
                stop_flag.store(true, Ordering::SeqCst);
                abort_flag.store(true, Ordering::SeqCst);
                let _ = mux_handle.join();
                Err(e)
            }
            Err(_) => {
                stop_flag.store(true, Ordering::SeqCst);
                abort_flag.store(true, Ordering::SeqCst);
                let _ = mux_handle.join();
                Err(CaptureError(
                    "Timed out initializing Windows capture pipeline.".to_string(),
                ))
            }
        }
    }
}

struct WinNativeCaptureSession {
    stop_flag: Arc<AtomicBool>,
    abort_flag: Arc<AtomicBool>,
    health: Arc<Mutex<CaptureHealth>>,
    result_rx: Receiver<Result<CaptureResult, CaptureError>>,
    mux_handle: Option<JoinHandle<()>>,
}

impl CaptureSession for WinNativeCaptureSession {
    fn poll_health(&mut self) -> CaptureHealth {
        self.health
            .lock()
            .map(|g| g.clone())
            .unwrap_or(CaptureHealth::Healthy)
    }

    fn stop(mut self: Box<Self>) -> Result<CaptureResult, CaptureError> {
        self.stop_flag.store(true, Ordering::SeqCst);
        if let Some(handle) = self.mux_handle.take() {
            let _ = handle.join();
        }
        self.result_rx.recv().unwrap_or_else(|_| {
            Err(CaptureError(
                "Capture muxer exited without returning a result.".to_string(),
            ))
        })
    }

    fn abort(mut self: Box<Self>) {
        self.abort_flag.store(true, Ordering::SeqCst);
        self.stop_flag.store(true, Ordering::SeqCst);
        if let Some(handle) = self.mux_handle.take() {
            let _ = handle.join();
        }
    }
}

impl Drop for WinNativeCaptureSession {
    fn drop(&mut self) {
        self.abort_flag.store(true, Ordering::SeqCst);
        self.stop_flag.store(true, Ordering::SeqCst);
        if let Some(handle) = self.mux_handle.take() {
            let _ = handle.join();
        }
    }
}

struct ComGuard {
    uninit: bool,
}

impl ComGuard {
    fn init_mta() -> Self {
        // SAFETY: Initializing multithreaded COM apartment on the current worker thread.
        let hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        Self { uninit: hr.is_ok() }
    }
}

impl Drop for ComGuard {
    fn drop(&mut self) {
        if self.uninit {
            // SAFETY: Paired with a successful `CoInitializeEx` on this same thread.
            unsafe { CoUninitialize() };
        }
    }
}

struct MfGuard;

impl MfGuard {
    fn startup() -> Result<Self, CaptureError> {
        // SAFETY: `MFStartup` initializes Media Foundation reference count for this session.
        unsafe { MFStartup(MF_VERSION, MFSTARTUP_NOSOCKET) }
            .map_err(|e| CaptureError(format!("MFStartup failed: {e}")))?;
        Ok(Self)
    }
}

impl Drop for MfGuard {
    fn drop(&mut self) {
        // SAFETY: Paired 1-to-1 with `MFStartup` above.
        let _ = unsafe { MFShutdown() };
    }
}

struct AudioPacket {
    qpc: i64,
    pcm: Vec<u8>,
}

fn run_mux_thread(
    config: CaptureConfig,
    sink: CaptureSink,
    stop_flag: Arc<AtomicBool>,
    abort_flag: Arc<AtomicBool>,
    health: Arc<Mutex<CaptureHealth>>,
    ready_tx: Sender<Result<(), CaptureError>>,
    result_tx: Sender<Result<CaptureResult, CaptureError>>,
) {
    let _com = ComGuard::init_mta();
    let _mf = match MfGuard::startup() {
        Ok(g) => g,
        Err(e) => {
            let _ = ready_tx.send(Err(e));
            return;
        }
    };

    let qpc_freq = query_qpc_freq();
    if qpc_freq <= 0 {
        let _ = ready_tx.send(Err(CaptureError(
            "QueryPerformanceFrequency returned non-positive frequency.".to_string(),
        )));
        return;
    }

    let (out_w, out_h) = config.preset.dimensions();
    let fps = config.preset.fps();
    let frame_dur_hns = 10_000_000i64 / i64::from(fps);
    let frame_interval = Duration::from_nanos(1_000_000_000 / u64::from(fps));

    // 1. Create D3D11 device with BGRA + MULTITHREADED support.
    let (d3d_device, d3d_context) = match create_d3d11_device() {
        Ok(pair) => pair,
        Err(e) => {
            let _ = ready_tx.send(Err(e));
            return;
        }
    };

    let winrt_device = match create_winrt_d3d_device(&d3d_device) {
        Ok(dev) => dev,
        Err(e) => {
            let _ = ready_tx.send(Err(e));
            return;
        }
    };

    // 2. Create WGC capture item (Wow.exe HWND with Primary Monitor fallback).
    let capture_item = match create_capture_item(config.target_window.as_ref()) {
        Ok(item) => item,
        Err(e) => {
            let _ = ready_tx.send(Err(e));
            return;
        }
    };
    let initial_size = match capture_item.Size() {
        Ok(sz) if sz.Width > 0 && sz.Height > 0 => sz,
        _ => SizeInt32 {
            Width: out_w as i32,
            Height: out_h as i32,
        },
    };

    let frame_pool = match Direct3D11CaptureFramePool::CreateFreeThreaded(
        &winrt_device,
        DirectXPixelFormat::B8G8R8A8UIntNormalized,
        2,
        initial_size,
    ) {
        Ok(p) => p,
        Err(e) => {
            let _ = ready_tx.send(Err(CaptureError(format!(
                "Direct3D11CaptureFramePool failed: {e}"
            ))));
            return;
        }
    };

    let capture_session = match frame_pool.CreateCaptureSession(&capture_item) {
        Ok(s) => s,
        Err(e) => {
            let _ = ready_tx.send(Err(CaptureError(format!(
                "CreateCaptureSession failed: {e}"
            ))));
            return;
        }
    };
    try_disable_capture_border(&capture_session);

    // 3. Create Media Foundation IMFSinkWriter (MPEG4 container for `.mp4.part`, HW H.264 -> SW fallback).
    let want_audio = config.audio_mode != RecordingAudioMode::Off;
    let writer_setup = match create_sink_writer(
        &config.output_part_path,
        &d3d_device,
        config.preset,
        want_audio,
    ) {
        Ok(w) => w,
        Err(e) => {
            let _ = ready_tx.send(Err(e));
            return;
        }
    };

    let sink_writer = writer_setup.writer;
    let video_stream_idx = writer_setup.video_stream_idx;
    let audio_stream_idx = writer_setup.audio_stream_idx;
    let encoder_label = writer_setup.encoder_label;
    let use_dxgi_samples = writer_setup.use_dxgi_samples;

    // 4. Start WGC capture.
    if let Err(e) = capture_session.StartCapture() {
        let _ = ready_tx.send(Err(CaptureError(format!(
            "GraphicsCaptureSession::StartCapture failed: {e}"
        ))));
        return;
    }

    // 5. Start optional WASAPI audio capture thread.
    let (audio_tx, audio_rx) = mpsc::channel::<AudioPacket>();
    let mut actual_audio_wire = config.audio_mode.wire_str().to_string();
    let audio_thread = if audio_stream_idx.is_some() {
        let target_pid = config.target_window.as_ref().map(|w| w.pid);
        let requested_mode = config.audio_mode;
        let audio_stop = Arc::clone(&stop_flag);
        let audio_sink = sink.clone();
        let (mode_tx, mode_rx) = mpsc::channel::<String>();
        let handle = thread::Builder::new()
            .name("rec-audio".to_string())
            .spawn(move || {
                run_audio_thread(
                    requested_mode,
                    target_pid,
                    audio_stop,
                    audio_tx,
                    audio_sink,
                    mode_tx,
                );
            })
            .ok();
        if let Ok(resolved) = mode_rx.recv_timeout(Duration::from_secs(3)) {
            actual_audio_wire = resolved;
        }
        handle
    } else {
        None
    };

    // Signal successful startup to caller!
    let _ = ready_tx.send(Ok(()));

    // 6. Main mux loop: WGC frame ingest + D3D11 VideoProcessor mod-16 NV12 + idle frame repeat + QPC Frame-0 Anchor.
    let mut pool_size = initial_size;
    let mut vp_state: Option<VideoProcessorState> = None;
    let mut last_bgra: Option<(ID3D11Texture2D, u32, u32)> = None;
    let mut frame0_utc_ms: Option<i64> = None;
    let mut qpc_zero: Option<i64> = None;
    let mut last_video_pts_hns: i64 = -1;
    let mut last_audio_pts_hns: i64 = -1;
    let mut next_tick = Instant::now();

    while !stop_flag.load(Ordering::Relaxed) {
        let mut got_new_frame = false;
        while let Ok(frame) = frame_pool.TryGetNextFrame() {
            if let Ok(content_sz) = frame.ContentSize()
                && content_sz.Width > 0
                && content_sz.Height > 0
                && (content_sz.Width != pool_size.Width || content_sz.Height != pool_size.Height)
            {
                let _ = frame_pool.Recreate(
                    &winrt_device,
                    DirectXPixelFormat::B8G8R8A8UIntNormalized,
                    2,
                    content_sz,
                );
                pool_size = content_sz;
            }
            if let Ok(surface) = frame.Surface()
                && let Ok(access) = surface.cast::<IDirect3DDxgiInterfaceAccess>()
                // SAFETY: `IDirect3DDxgiInterfaceAccess::GetInterface` returns the backing `ID3D11Texture2D` for this frame.
                && let Ok(src_tex) = unsafe { access.GetInterface::<ID3D11Texture2D>() }
                && let Ok(copied) =
                    copy_bgra_snapshot(&d3d_device, &d3d_context, &src_tex, &mut last_bgra)
            {
                got_new_frame = copied;
            }
            let _ = frame.Close();
        }

        // Submit either the newly arrived frame or repeat the last captured frame when WGC is idle (G4).
        if let Some((ref bgra_tex, src_w, src_h)) = last_bgra {
            let now_qpc = query_qpc();
            let q0 = match qpc_zero {
                Some(q) => q,
                None => {
                    frame0_utc_ms = Some(now_utc_ms());
                    qpc_zero = Some(now_qpc);
                    now_qpc
                }
            };
            let raw_pts = compute_pts_hns(now_qpc, q0, qpc_freq).unwrap_or(0);
            let pts_hns = if last_video_pts_hns < 0 {
                0
            } else {
                raw_pts.max(last_video_pts_hns + 1)
            };

            if let Err(e) = encode_video_frame(
                &d3d_device,
                &d3d_context,
                &sink_writer,
                video_stream_idx,
                bgra_tex,
                src_w,
                src_h,
                out_w,
                out_h,
                pts_hns,
                frame_dur_hns,
                use_dxgi_samples,
                &mut vp_state,
            ) {
                if let Ok(mut g) = health.lock() {
                    *g = CaptureHealth::Failed(e.0);
                }
                break;
            }
            last_video_pts_hns = pts_hns;
            let _ = got_new_frame;
        }

        // Drain WASAPI audio packets, strictly dropping any packet arriving before frame0 (G4).
        while let Ok(pkt) = audio_rx.try_recv() {
            let (Some(a_idx), Some(q0)) = (audio_stream_idx, qpc_zero) else {
                // Drop pre-frame0 audio packets so negative PTS is never submitted!
                continue;
            };
            let Some(raw_pts) = compute_pts_hns(pkt.qpc, q0, qpc_freq) else {
                continue;
            };
            let pts_hns = if last_audio_pts_hns < 0 {
                raw_pts
            } else {
                raw_pts.max(last_audio_pts_hns + 1)
            };
            let frame_count = pkt.pcm.len() / usize::from(AUDIO_BLOCK_ALIGN);
            if frame_count == 0 {
                continue;
            }
            let dur_hns = (frame_count as i64 * 10_000_000) / i64::from(AUDIO_SAMPLE_RATE);
            if write_pcm_sample(&sink_writer, a_idx, &pkt.pcm, pts_hns, dur_hns).is_ok() {
                last_audio_pts_hns = pts_hns;
            }
        }

        next_tick += frame_interval;
        let now = Instant::now();
        if next_tick > now {
            thread::sleep(next_tick - now);
        } else {
            next_tick = now;
        }
    }

    // Stop WGC & audio thread before finalizing IMFSinkWriter.
    let _ = capture_session.Close();
    let _ = frame_pool.Close();
    if let Some(handle) = audio_thread {
        let _ = handle.join();
    }

    if abort_flag.load(Ordering::SeqCst) {
        let _ = result_tx.send(Err(CaptureError("Capture aborted.".to_string())));
        return;
    }

    // SAFETY: `IMFSinkWriter::Finalize` flushes and writes the MP4 `moov` atom cleanly.
    let finalize_res = unsafe { sink_writer.Finalize() };
    let res = match finalize_res {
        Ok(()) => {
            let duration_s = if last_video_pts_hns >= 0 {
                ((last_video_pts_hns + frame_dur_hns) as f64) / 10_000_000.0
            } else {
                0.0
            };
            Ok(CaptureResult {
                frame0_utc_ms: frame0_utc_ms.unwrap_or_else(now_utc_ms),
                duration_s,
                width: out_w,
                height: out_h,
                fps,
                encoder: encoder_label,
                audio: actual_audio_wire,
            })
        }
        Err(e) => Err(CaptureError(format!("IMFSinkWriter::Finalize failed: {e}"))),
    };
    let _ = result_tx.send(res);
}

fn create_d3d11_device() -> Result<(ID3D11Device, ID3D11DeviceContext), CaptureError> {
    // Omitting `D3D11_CREATE_DEVICE_SINGLETHREADED` keeps the device multithreaded, and we also
    // enable `ID3D11Multithread::SetMultithreadProtected(true)` below.
    let flags = D3D11_CREATE_DEVICE_BGRA_SUPPORT;
    let levels = [D3D_FEATURE_LEVEL_11_0];
    let mut device: Option<ID3D11Device> = None;
    let mut context: Option<ID3D11DeviceContext> = None;

    // SAFETY: Standard D3D11 device creation with valid stack pointers.
    unsafe {
        D3D11CreateDevice(
            None,
            D3D_DRIVER_TYPE_HARDWARE,
            windows::Win32::Foundation::HMODULE::default(),
            flags,
            Some(&levels),
            D3D11_SDK_VERSION,
            Some(&mut device),
            None,
            Some(&mut context),
        )
    }
    .map_err(|e| CaptureError(format!("D3D11CreateDevice failed: {e}")))?;

    let device =
        device.ok_or_else(|| CaptureError("D3D11CreateDevice returned null device".into()))?;
    let context =
        context.ok_or_else(|| CaptureError("D3D11CreateDevice returned null context".into()))?;

    if let Ok(mt) = device.cast::<ID3D11Multithread>() {
        // SAFETY: Enable D3D11 multithread protection for shared WGC + VideoProcessor + MF access.
        unsafe {
            let _ = mt.SetMultithreadProtected(true);
        }
    }
    Ok((device, context))
}

fn create_winrt_d3d_device(device: &ID3D11Device) -> Result<IDirect3DDevice, CaptureError> {
    let dxgi: IDXGIDevice = device
        .cast()
        .map_err(|e| CaptureError(format!("ID3D11Device -> IDXGIDevice cast failed: {e}")))?;
    // SAFETY: Wraps a valid `IDXGIDevice` into a WinRT `IDirect3DDevice` for WGC frame pool creation.
    let inspectable = unsafe { CreateDirect3D11DeviceFromDXGIDevice(&dxgi) }
        .map_err(|e| CaptureError(format!("CreateDirect3D11DeviceFromDXGIDevice failed: {e}")))?;
    inspectable
        .cast()
        .map_err(|e| CaptureError(format!("IInspectable -> IDirect3DDevice cast failed: {e}")))
}

fn create_capture_item(target: Option<&TargetWindow>) -> Result<GraphicsCaptureItem, CaptureError> {
    let interop = windows_core::factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>()
        .map_err(|e| CaptureError(format!("IGraphicsCaptureItemInterop factory failed: {e}")))?;

    if let Some(t) = target
        && t.hwnd != 0
    {
        let hwnd = HWND(t.hwnd as *mut core::ffi::c_void);
        // SAFETY: Creating a WGC item for a discovered top-level HWND; falls back to monitor if invalid.
        if let Ok(item) = unsafe { interop.CreateForWindow::<GraphicsCaptureItem>(hwnd) } {
            return Ok(item);
        }
    }

    // Primary Monitor fallback.
    let hmon = if let Some(t) = target
        && t.fallback_monitor != 0
    {
        HMONITOR(t.fallback_monitor as *mut core::ffi::c_void)
    } else {
        // SAFETY: `MonitorFromPoint((0,0), MONITOR_DEFAULTTOPRIMARY)` always returns the primary monitor.
        unsafe { MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY) }
    };

    // SAFETY: Creating a WGC item for a valid HMONITOR handle.
    unsafe { interop.CreateForMonitor::<GraphicsCaptureItem>(hmon) }
        .map_err(|e| CaptureError(format!("CreateForMonitor failed: {e}")))
}

fn try_disable_capture_border(session: &GraphicsCaptureSession) {
    let supported = ApiInformation::IsPropertyPresent(
        &HSTRING::from("Windows.Graphics.Capture.GraphicsCaptureSession"),
        &HSTRING::from("IsBorderRequired"),
    )
    .unwrap_or(false);
    if !supported {
        return;
    }
    if let Ok(op) = GraphicsCaptureAccess::RequestAccessAsync(GraphicsCaptureAccessKind::Borderless)
    {
        let _ = op.join();
    }
    let _ = session.SetIsBorderRequired(false);
}

struct SinkWriterSetup {
    writer: IMFSinkWriter,
    video_stream_idx: u32,
    audio_stream_idx: Option<u32>,
    encoder_label: String,
    use_dxgi_samples: bool,
}

fn create_sink_writer(
    part_path: &Path,
    d3d_device: &ID3D11Device,
    preset: RecordingPreset,
    want_audio: bool,
) -> Result<SinkWriterSetup, CaptureError> {
    // Try hardware-accelerated encoder first (`IMFDXGIDeviceManager` + `MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS`).
    if let Ok(hw) = create_sink_writer_inner(part_path, Some(d3d_device), preset, want_audio, true)
    {
        return Ok(hw);
    }
    // Automatic fallback to Windows software H.264 MFT.
    create_sink_writer_inner(part_path, None, preset, want_audio, false)
}

fn create_sink_writer_inner(
    part_path: &Path,
    d3d_device: Option<&ID3D11Device>,
    preset: RecordingPreset,
    want_audio: bool,
    hardware: bool,
) -> Result<SinkWriterSetup, CaptureError> {
    let (out_w, out_h) = preset.dimensions();
    let fps = preset.fps();
    let bitrate = preset.bitrate_bps();

    let mut attrs: Option<IMFAttributes> = None;
    // SAFETY: `MFCreateAttributes` allocates an `IMFAttributes` store.
    unsafe { MFCreateAttributes(&mut attrs, 6) }
        .map_err(|e| CaptureError(format!("MFCreateAttributes failed: {e}")))?;
    let attrs = attrs.ok_or_else(|| CaptureError("MFCreateAttributes returned null".into()))?;

    // SAFETY: Explicit MPEG4 container attribute is mandatory for `.mp4.part` output paths (G4).
    unsafe {
        attrs
            .SetGUID(&MF_TRANSCODE_CONTAINERTYPE, &MFTranscodeContainerType_MPEG4)
            .map_err(|e| CaptureError(format!("SetGUID(MPEG4) failed: {e}")))?;
        attrs
            .SetUINT32(
                &MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS,
                u32::from(hardware),
            )
            .map_err(|e| CaptureError(format!("SetUINT32(HW) failed: {e}")))?;
        let _ = attrs.SetUINT32(&MF_LOW_LATENCY, 1);

        if hardware && let Some(dev) = d3d_device {
            let mut reset_token = 0u32;
            let mut mgr: Option<IMFDXGIDeviceManager> = None;
            MFCreateDXGIDeviceManager(&mut reset_token, &mut mgr)
                .map_err(|e| CaptureError(format!("MFCreateDXGIDeviceManager failed: {e}")))?;
            if let Some(m) = mgr {
                m.ResetDevice(dev, reset_token)
                    .map_err(|e| CaptureError(format!("ResetDevice failed: {e}")))?;
                attrs
                    .SetUnknown(&MF_SINK_WRITER_D3D_MANAGER, &m)
                    .map_err(|e| CaptureError(format!("SetUnknown(D3D_MANAGER) failed: {e}")))?;
            }
        }
    }

    let wide_path = to_wide_null(part_path.as_os_str());
    // SAFETY: `wide_path` is null-terminated UTF-16 and `attrs` is a valid `IMFAttributes`.
    let writer: IMFSinkWriter =
        unsafe { MFCreateSinkWriterFromURL(PCWSTR(wide_path.as_ptr()), None, &attrs) }
            .map_err(|e| CaptureError(format!("MFCreateSinkWriterFromURL failed: {e}")))?;

    let video_out = build_h264_output_type(out_w, out_h, fps, bitrate)?;
    // SAFETY: Adding the H.264 output stream to the newly created sink writer.
    let video_stream_idx = unsafe { writer.AddStream(&video_out) }
        .map_err(|e| CaptureError(format!("AddStream(H264) failed: {e}")))?;

    let video_in = build_nv12_input_type(out_w, out_h, fps)?;
    // SAFETY: Matching NV12 input media type (same nominal range & YUV matrix) for video stream.
    unsafe { writer.SetInputMediaType(video_stream_idx, &video_in, None) }
        .map_err(|e| CaptureError(format!("SetInputMediaType(NV12) failed: {e}")))?;

    let audio_stream_idx = if want_audio {
        let audio_out = build_aac_output_type()?;
        // SAFETY: Adding optional AAC audio stream.
        let idx = unsafe { writer.AddStream(&audio_out) }
            .map_err(|e| CaptureError(format!("AddStream(AAC) failed: {e}")))?;
        let audio_in = build_pcm_input_type()?;
        // SAFETY: Setting 48 kHz stereo 16-bit PCM input type for the AAC stream.
        unsafe { writer.SetInputMediaType(idx, &audio_in, None) }
            .map_err(|e| CaptureError(format!("SetInputMediaType(PCM) failed: {e}")))?;
        Some(idx)
    } else {
        None
    };

    // SAFETY: Begins writing to the configured sink writer streams.
    unsafe { writer.BeginWriting() }
        .map_err(|e| CaptureError(format!("IMFSinkWriter::BeginWriting failed: {e}")))?;

    Ok(SinkWriterSetup {
        writer,
        video_stream_idx,
        audio_stream_idx,
        encoder_label: if hardware {
            "hardware".to_string()
        } else {
            "software".to_string()
        },
        use_dxgi_samples: hardware,
    })
}

fn build_h264_output_type(
    w: u32,
    h: u32,
    fps: u32,
    bitrate: u32,
) -> Result<IMFMediaType, CaptureError> {
    // SAFETY: Standard Media Foundation `IMFMediaType` construction and attribute writes.
    unsafe {
        let mt = MFCreateMediaType()
            .map_err(|e| CaptureError(format!("MFCreateMediaType(H264) failed: {e}")))?;
        mt.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)
            .map_err(|e| CaptureError(e.to_string()))?;
        mt.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_H264)
            .map_err(|e| CaptureError(e.to_string()))?;
        mt.SetUINT32(&MF_MT_AVG_BITRATE, bitrate)
            .map_err(|e| CaptureError(e.to_string()))?;
        mt.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)
            .map_err(|e| CaptureError(e.to_string()))?;
        mt.SetUINT64(&MF_MT_FRAME_SIZE, pack_u64(w, h))
            .map_err(|e| CaptureError(e.to_string()))?;
        mt.SetUINT64(&MF_MT_FRAME_RATE, pack_u64(fps, 1))
            .map_err(|e| CaptureError(e.to_string()))?;
        mt.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, pack_u64(1, 1))
            .map_err(|e| CaptureError(e.to_string()))?;
        mt.SetUINT32(&MF_MT_MPEG2_PROFILE, eAVEncH264VProfile_Main.0 as u32)
            .map_err(|e| CaptureError(e.to_string()))?;
        mt.SetUINT32(&MF_MT_MAX_KEYFRAME_SPACING, fps.saturating_mul(2))
            .map_err(|e| CaptureError(e.to_string()))?;
        mt.SetUINT32(&MF_MT_VIDEO_NOMINAL_RANGE, MFNominalRange_16_235.0 as u32)
            .map_err(|e| CaptureError(e.to_string()))?;
        mt.SetUINT32(&MF_MT_YUV_MATRIX, MFVideoTransferMatrix_BT709.0 as u32)
            .map_err(|e| CaptureError(e.to_string()))?;
        Ok(mt)
    }
}

fn build_nv12_input_type(w: u32, h: u32, fps: u32) -> Result<IMFMediaType, CaptureError> {
    // SAFETY: Standard Media Foundation `IMFMediaType` construction with matched color attributes.
    unsafe {
        let mt = MFCreateMediaType()
            .map_err(|e| CaptureError(format!("MFCreateMediaType(NV12) failed: {e}")))?;
        mt.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)
            .map_err(|e| CaptureError(e.to_string()))?;
        mt.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_NV12)
            .map_err(|e| CaptureError(e.to_string()))?;
        mt.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)
            .map_err(|e| CaptureError(e.to_string()))?;
        mt.SetUINT64(&MF_MT_FRAME_SIZE, pack_u64(w, h))
            .map_err(|e| CaptureError(e.to_string()))?;
        mt.SetUINT64(&MF_MT_FRAME_RATE, pack_u64(fps, 1))
            .map_err(|e| CaptureError(e.to_string()))?;
        mt.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, pack_u64(1, 1))
            .map_err(|e| CaptureError(e.to_string()))?;
        mt.SetUINT32(&MF_MT_VIDEO_NOMINAL_RANGE, MFNominalRange_16_235.0 as u32)
            .map_err(|e| CaptureError(e.to_string()))?;
        mt.SetUINT32(&MF_MT_YUV_MATRIX, MFVideoTransferMatrix_BT709.0 as u32)
            .map_err(|e| CaptureError(e.to_string()))?;
        Ok(mt)
    }
}

fn build_aac_output_type() -> Result<IMFMediaType, CaptureError> {
    // SAFETY: Standard Media Foundation AAC output media type configuration.
    unsafe {
        let mt = MFCreateMediaType()
            .map_err(|e| CaptureError(format!("MFCreateMediaType(AAC) failed: {e}")))?;
        mt.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)
            .map_err(|e| CaptureError(e.to_string()))?;
        mt.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_AAC)
            .map_err(|e| CaptureError(e.to_string()))?;
        mt.SetUINT32(
            &MF_MT_AUDIO_BITS_PER_SAMPLE,
            u32::from(AUDIO_BITS_PER_SAMPLE),
        )
        .map_err(|e| CaptureError(e.to_string()))?;
        mt.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, AUDIO_SAMPLE_RATE)
            .map_err(|e| CaptureError(e.to_string()))?;
        mt.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, u32::from(AUDIO_CHANNELS))
            .map_err(|e| CaptureError(e.to_string()))?;
        mt.SetUINT32(
            &MF_MT_AUDIO_AVG_BYTES_PER_SECOND,
            AUDIO_AAC_BITRATE_BYTES_PER_SEC,
        )
        .map_err(|e| CaptureError(e.to_string()))?;
        Ok(mt)
    }
}

fn build_pcm_input_type() -> Result<IMFMediaType, CaptureError> {
    // SAFETY: Standard Media Foundation 48 kHz stereo 16-bit PCM input media type configuration.
    unsafe {
        let mt = MFCreateMediaType()
            .map_err(|e| CaptureError(format!("MFCreateMediaType(PCM) failed: {e}")))?;
        mt.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)
            .map_err(|e| CaptureError(e.to_string()))?;
        mt.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_PCM)
            .map_err(|e| CaptureError(e.to_string()))?;
        mt.SetUINT32(
            &MF_MT_AUDIO_BITS_PER_SAMPLE,
            u32::from(AUDIO_BITS_PER_SAMPLE),
        )
        .map_err(|e| CaptureError(e.to_string()))?;
        mt.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, AUDIO_SAMPLE_RATE)
            .map_err(|e| CaptureError(e.to_string()))?;
        mt.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, u32::from(AUDIO_CHANNELS))
            .map_err(|e| CaptureError(e.to_string()))?;
        mt.SetUINT32(&MF_MT_AUDIO_BLOCK_ALIGNMENT, u32::from(AUDIO_BLOCK_ALIGN))
            .map_err(|e| CaptureError(e.to_string()))?;
        mt.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, AUDIO_AVG_BYTES_PER_SEC)
            .map_err(|e| CaptureError(e.to_string()))?;
        mt.SetUINT32(&MF_MT_ALL_SAMPLES_INDEPENDENT, 1)
            .map_err(|e| CaptureError(e.to_string()))?;
        Ok(mt)
    }
}

fn copy_bgra_snapshot(
    device: &ID3D11Device,
    context: &ID3D11DeviceContext,
    src: &ID3D11Texture2D,
    slot: &mut Option<(ID3D11Texture2D, u32, u32)>,
) -> Result<bool, CaptureError> {
    let mut desc = D3D11_TEXTURE2D_DESC::default();
    // SAFETY: Querying texture description into a valid stack struct.
    unsafe { src.GetDesc(&mut desc) };
    if desc.Width == 0 || desc.Height == 0 {
        return Ok(false);
    }

    let needs_alloc = match slot {
        Some((_, w, h)) => *w != desc.Width || *h != desc.Height,
        None => true,
    };
    if needs_alloc {
        let copy_desc = D3D11_TEXTURE2D_DESC {
            Width: desc.Width,
            Height: desc.Height,
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: (D3D11_BIND_SHADER_RESOURCE.0 | D3D11_BIND_RENDER_TARGET.0) as u32,
            CPUAccessFlags: 0,
            MiscFlags: 0,
        };
        let mut tex: Option<ID3D11Texture2D> = None;
        // SAFETY: Allocating a GPU-only BGRA8 texture matching the source WGC dimensions.
        unsafe { device.CreateTexture2D(&copy_desc, None, Some(&mut tex)) }
            .map_err(|e| CaptureError(format!("CreateTexture2D(BGRA snapshot) failed: {e}")))?;
        let tex = tex.ok_or_else(|| CaptureError("CreateTexture2D returned null".into()))?;
        *slot = Some((tex, desc.Width, desc.Height));
    }

    if let Some((ref dst, _, _)) = *slot {
        // SAFETY: Both textures share identical dimensions and BGRA8 format.
        unsafe { context.CopyResource(dst, src) };
    }
    Ok(true)
}

struct VideoProcessorState {
    src_w: u32,
    src_h: u32,
    video_device: ID3D11VideoDevice,
    video_context: ID3D11VideoContext,
    enumerator: ID3D11VideoProcessorEnumerator,
    processor: ID3D11VideoProcessor,
    nv12_out: ID3D11Texture2D,
    output_view: ID3D11VideoProcessorOutputView,
    nv12_staging: Option<ID3D11Texture2D>,
}

impl VideoProcessorState {
    fn create(
        device: &ID3D11Device,
        context: &ID3D11DeviceContext,
        src_w: u32,
        src_h: u32,
        out_w: u32,
        out_h: u32,
        need_staging: bool,
    ) -> Result<Self, CaptureError> {
        let video_device: ID3D11VideoDevice = device
            .cast()
            .map_err(|e| CaptureError(format!("ID3D11VideoDevice cast failed: {e}")))?;
        let video_context: ID3D11VideoContext = context
            .cast()
            .map_err(|e| CaptureError(format!("ID3D11VideoContext cast failed: {e}")))?;

        let content_desc = D3D11_VIDEO_PROCESSOR_CONTENT_DESC {
            InputFrameFormat: D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE,
            InputWidth: src_w,
            InputHeight: src_h,
            OutputWidth: out_w,
            OutputHeight: out_h,
            Usage: D3D11_VIDEO_USAGE_PLAYBACK_NORMAL,
            ..Default::default()
        };

        // SAFETY: Creating D3D11 VideoProcessor enumerator & processor for BGRA -> NV12 conversion.
        let enumerator = unsafe { video_device.CreateVideoProcessorEnumerator(&content_desc) }
            .map_err(|e| CaptureError(format!("CreateVideoProcessorEnumerator failed: {e}")))?;
        // SAFETY: Creating D3D11 VideoProcessor from the enumerator above.
        let processor = unsafe { video_device.CreateVideoProcessor(&enumerator, 0) }
            .map_err(|e| CaptureError(format!("CreateVideoProcessor failed: {e}")))?;

        let nv12_desc = D3D11_TEXTURE2D_DESC {
            Width: out_w,
            Height: out_h,
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_NV12,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: D3D11_BIND_RENDER_TARGET.0 as u32,
            CPUAccessFlags: 0,
            MiscFlags: 0,
        };
        let mut nv12_out: Option<ID3D11Texture2D> = None;
        // SAFETY: Creating fixed mod-16 NV12 output texture.
        unsafe { device.CreateTexture2D(&nv12_desc, None, Some(&mut nv12_out)) }
            .map_err(|e| CaptureError(format!("CreateTexture2D(NV12) failed: {e}")))?;
        let nv12_out = nv12_out.ok_or_else(|| CaptureError("NV12 texture was null".into()))?;

        let ov_desc = D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC {
            ViewDimension: D3D11_VPOV_DIMENSION_TEXTURE2D,
            Anonymous: D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC_0 {
                Texture2D: D3D11_TEX2D_VPOV { MipSlice: 0 },
            },
        };
        let mut output_view: Option<ID3D11VideoProcessorOutputView> = None;
        // SAFETY: Creating VideoProcessor output view targeting `nv12_out`.
        unsafe {
            video_device.CreateVideoProcessorOutputView(
                &nv12_out,
                &enumerator,
                &ov_desc,
                Some(&mut output_view),
            )
        }
        .map_err(|e| CaptureError(format!("CreateVideoProcessorOutputView failed: {e}")))?;
        let output_view =
            output_view.ok_or_else(|| CaptureError("VideoProcessorOutputView was null".into()))?;

        let nv12_staging = if need_staging {
            let stg_desc = D3D11_TEXTURE2D_DESC {
                Width: out_w,
                Height: out_h,
                MipLevels: 1,
                ArraySize: 1,
                Format: DXGI_FORMAT_NV12,
                SampleDesc: DXGI_SAMPLE_DESC {
                    Count: 1,
                    Quality: 0,
                },
                Usage: D3D11_USAGE_STAGING,
                BindFlags: 0,
                CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
                MiscFlags: 0,
            };
            let mut stg: Option<ID3D11Texture2D> = None;
            // SAFETY: Creating CPU-readable NV12 staging texture for software fallback path.
            unsafe { device.CreateTexture2D(&stg_desc, None, Some(&mut stg)) }
                .map_err(|e| CaptureError(format!("CreateTexture2D(NV12 staging) failed: {e}")))?;
            stg
        } else {
            None
        };

        Ok(Self {
            src_w,
            src_h,
            video_device,
            video_context,
            enumerator,
            processor,
            nv12_out,
            output_view,
            nv12_staging,
        })
    }
}

#[allow(clippy::too_many_arguments)]
fn encode_video_frame(
    device: &ID3D11Device,
    context: &ID3D11DeviceContext,
    writer: &IMFSinkWriter,
    stream_idx: u32,
    bgra_tex: &ID3D11Texture2D,
    src_w: u32,
    src_h: u32,
    out_w: u32,
    out_h: u32,
    pts_hns: i64,
    dur_hns: i64,
    use_dxgi_samples: bool,
    vp_slot: &mut Option<VideoProcessorState>,
) -> Result<(), CaptureError> {
    let rebuild = match vp_slot {
        Some(vp) => vp.src_w != src_w || vp.src_h != src_h,
        None => true,
    };
    if rebuild {
        *vp_slot = Some(VideoProcessorState::create(
            device,
            context,
            src_w,
            src_h,
            out_w,
            out_h,
            !use_dxgi_samples,
        )?);
    }
    let vp = vp_slot.as_ref().expect("VideoProcessorState initialized");

    let iv_desc = D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC {
        FourCC: 0,
        ViewDimension: D3D11_VPIV_DIMENSION_TEXTURE2D,
        Anonymous: D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC_0 {
            Texture2D: D3D11_TEX2D_VPIV {
                MipSlice: 0,
                ArraySlice: 0,
            },
        },
    };
    let mut input_view = None;
    // SAFETY: Creating transient input view for `bgra_tex` matching `vp.enumerator`.
    unsafe {
        vp.video_device.CreateVideoProcessorInputView(
            bgra_tex,
            &vp.enumerator,
            &iv_desc,
            Some(&mut input_view),
        )
    }
    .map_err(|e| CaptureError(format!("CreateVideoProcessorInputView failed: {e}")))?;

    let src_rect = RECT {
        left: 0,
        top: 0,
        right: src_w as i32,
        bottom: src_h as i32,
    };
    let dst_rect = letterbox_rect(src_w, src_h, out_w, out_h);
    let target_rect = RECT {
        left: 0,
        top: 0,
        right: out_w as i32,
        bottom: out_h as i32,
    };
    let black = D3D11_VIDEO_COLOR {
        Anonymous: windows::Win32::Graphics::Direct3D11::D3D11_VIDEO_COLOR_0 {
            RGBA: D3D11_VIDEO_COLOR_RGBA {
                R: 0.0,
                G: 0.0,
                B: 0.0,
                A: 1.0,
            },
        },
    };

    let mut stream = D3D11_VIDEO_PROCESSOR_STREAM {
        Enable: BOOL(1),
        OutputIndex: 0,
        InputFrameOrField: 0,
        PastFrames: 0,
        FutureFrames: 0,
        ppPastSurfaces: std::ptr::null_mut(),
        pInputSurface: ManuallyDrop::new(input_view),
        ppFutureSurfaces: std::ptr::null_mut(),
        ppPastSurfacesRight: std::ptr::null_mut(),
        pInputSurfaceRight: ManuallyDrop::new(None),
        ppFutureSurfacesRight: std::ptr::null_mut(),
    };

    // SAFETY: Invoking `VideoProcessorBlt` with valid source/dest/target rects and stream view;
    // `ManuallyDrop::drop` releases the COM input view cleanly immediately after the call.
    let blt_res = unsafe {
        vp.video_context
            .VideoProcessorSetOutputBackgroundColor(&vp.processor, false, &black);
        vp.video_context
            .VideoProcessorSetOutputTargetRect(&vp.processor, true, Some(&target_rect));
        vp.video_context
            .VideoProcessorSetStreamSourceRect(&vp.processor, 0, true, Some(&src_rect));
        vp.video_context
            .VideoProcessorSetStreamDestRect(&vp.processor, 0, true, Some(&dst_rect));
        let res = vp.video_context.VideoProcessorBlt(
            &vp.processor,
            &vp.output_view,
            0,
            std::slice::from_ref(&stream),
        );
        ManuallyDrop::drop(&mut stream.pInputSurface);
        res
    };
    blt_res.map_err(|e| CaptureError(format!("VideoProcessorBlt failed: {e}")))?;

    // Build IMFSample from DXGI surface (HW) or CPU-staged NV12 buffer (SW).
    // SAFETY: Standard Media Foundation sample & buffer creation.
    let sample = unsafe { MFCreateSample() }
        .map_err(|e| CaptureError(format!("MFCreateSample failed: {e}")))?;

    if use_dxgi_samples {
        // Clone into a fresh per-sample NV12 GPU texture so async HW MFT never reads a mutated frame.
        let copy_desc = D3D11_TEXTURE2D_DESC {
            Width: out_w,
            Height: out_h,
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_NV12,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: D3D11_BIND_RENDER_TARGET.0 as u32,
            CPUAccessFlags: 0,
            MiscFlags: 0,
        };
        let mut frame_nv12: Option<ID3D11Texture2D> = None;
        // SAFETY: Creating per-frame GPU NV12 texture copy and wrapping in `IMFMediaBuffer`.
        unsafe {
            device
                .CreateTexture2D(&copy_desc, None, Some(&mut frame_nv12))
                .map_err(|e| CaptureError(format!("CreateTexture2D(NV12 frame) failed: {e}")))?;
            let frame_nv12 =
                frame_nv12.ok_or_else(|| CaptureError("NV12 frame texture was null".into()))?;
            context.CopyResource(&frame_nv12, &vp.nv12_out);
            let media_buf = MFCreateDXGISurfaceBuffer(&ID3D11Texture2D::IID, &frame_nv12, 0, false)
                .map_err(|e| CaptureError(format!("MFCreateDXGISurfaceBuffer failed: {e}")))?;
            let buf_len = out_w * out_h * 3 / 2;
            media_buf
                .SetCurrentLength(buf_len)
                .map_err(|e| CaptureError(e.to_string()))?;
            sample
                .AddBuffer(&media_buf)
                .map_err(|e| CaptureError(e.to_string()))?;
        }
    } else if let Some(ref stg) = vp.nv12_staging {
        // SAFETY: Copy NV12 GPU output to staging texture, map read-only, pack tightly into MF memory buffer.
        unsafe {
            context.CopyResource(stg, &vp.nv12_out);
            let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
            context
                .Map(stg, 0, D3D11_MAP_READ, 0, Some(&mut mapped))
                .map_err(|e| CaptureError(format!("Map(NV12 staging) failed: {e}")))?;

            let buf_len = (out_w * out_h * 3 / 2) as usize;
            let media_buf = MFCreateMemoryBuffer(buf_len as u32)
                .map_err(|e| CaptureError(format!("MFCreateMemoryBuffer failed: {e}")))?;
            let mut dst_ptr: *mut u8 = std::ptr::null_mut();
            media_buf
                .Lock(&mut dst_ptr, None, None)
                .map_err(|e| CaptureError(e.to_string()))?;

            let src_ptr = mapped.pData as *const u8;
            let pitch = mapped.RowPitch as usize;
            let row_bytes = out_w as usize;
            let total_rows = (out_h as usize) + (out_h as usize) / 2;
            for r in 0..total_rows {
                std::ptr::copy_nonoverlapping(
                    src_ptr.add(r * pitch),
                    dst_ptr.add(r * row_bytes),
                    row_bytes,
                );
            }

            let _ = media_buf.Unlock();
            context.Unmap(stg, 0);
            media_buf
                .SetCurrentLength(buf_len as u32)
                .map_err(|e| CaptureError(e.to_string()))?;
            sample
                .AddBuffer(&media_buf)
                .map_err(|e| CaptureError(e.to_string()))?;
        }
    }

    // SAFETY: Submitting timestamped video sample to `IMFSinkWriter`.
    unsafe {
        sample
            .SetSampleTime(pts_hns)
            .map_err(|e| CaptureError(e.to_string()))?;
        sample
            .SetSampleDuration(dur_hns)
            .map_err(|e| CaptureError(e.to_string()))?;
        writer
            .WriteSample(stream_idx, &sample)
            .map_err(|e| CaptureError(format!("WriteSample(video) failed: {e}")))?;
    }
    Ok(())
}

fn write_pcm_sample(
    writer: &IMFSinkWriter,
    stream_idx: u32,
    pcm: &[u8],
    pts_hns: i64,
    dur_hns: i64,
) -> Result<(), CaptureError> {
    // SAFETY: Standard Media Foundation memory buffer copy and `WriteSample` for PCM audio.
    unsafe {
        let sample = MFCreateSample().map_err(|e| CaptureError(e.to_string()))?;
        let buf =
            MFCreateMemoryBuffer(pcm.len() as u32).map_err(|e| CaptureError(e.to_string()))?;
        let mut dst: *mut u8 = std::ptr::null_mut();
        buf.Lock(&mut dst, None, None)
            .map_err(|e| CaptureError(e.to_string()))?;
        std::ptr::copy_nonoverlapping(pcm.as_ptr(), dst, pcm.len());
        let _ = buf.Unlock();
        buf.SetCurrentLength(pcm.len() as u32)
            .map_err(|e| CaptureError(e.to_string()))?;
        sample
            .AddBuffer(&buf)
            .map_err(|e| CaptureError(e.to_string()))?;
        sample
            .SetSampleTime(pts_hns)
            .map_err(|e| CaptureError(e.to_string()))?;
        sample
            .SetSampleDuration(dur_hns)
            .map_err(|e| CaptureError(e.to_string()))?;
        writer
            .WriteSample(stream_idx, &sample)
            .map_err(|e| CaptureError(e.to_string()))?;
    }
    Ok(())
}

struct SendAudioClient(IAudioClient);

// SAFETY: `IAudioClient` returned by `ActivateAudioInterfaceAsync` is an MTA COM interface
// passed strictly from the Windows audio completion callback to our MTA `"rec-audio"` thread.
unsafe impl Send for SendAudioClient {}

type ActivationSlot = Arc<(
    Mutex<Option<Result<SendAudioClient, windows_core::Error>>>,
    Condvar,
)>;

/// Heap-owned WASAPI process-loopback activation parameters (`N5`).
///
/// Both `AUDIOCLIENT_ACTIVATION_PARAMS` and its `PROPVARIANT` wrapper live on the heap and are
/// moved into `ProcessLoopbackActivator` so Windows holds valid pointers for the entire lifetime
/// of `ActivateAudioInterfaceAsync`, even if the caller's 3 s wait times out early.
struct OwnedActivationParams {
    _params: Box<AUDIOCLIENT_ACTIVATION_PARAMS>,
    propvariant: Box<ManuallyDrop<PROPVARIANT>>,
}

impl OwnedActivationParams {
    fn new(wow_pid: u32) -> Self {
        let mut params = Box::new(AUDIOCLIENT_ACTIVATION_PARAMS {
            ActivationType: AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK,
            Anonymous: AUDIOCLIENT_ACTIVATION_PARAMS_0 {
                ProcessLoopbackParams: AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS {
                    TargetProcessId: wow_pid,
                    ProcessLoopbackMode: PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE,
                },
            },
        });
        let blob_ptr = (&mut *params as *mut AUDIOCLIENT_ACTIVATION_PARAMS).cast();
        let propvariant = Box::new(ManuallyDrop::new(PROPVARIANT {
            Anonymous: PROPVARIANT_0 {
                Anonymous: ManuallyDrop::new(PROPVARIANT_0_0 {
                    vt: VT_BLOB,
                    wReserved1: 0,
                    wReserved2: 0,
                    wReserved3: 0,
                    Anonymous: PROPVARIANT_0_0_0 {
                        blob: BLOB {
                            cbSize: std::mem::size_of::<AUDIOCLIENT_ACTIVATION_PARAMS>() as u32,
                            pBlobData: blob_ptr,
                        },
                    },
                }),
            },
        }));
        Self {
            _params: params,
            propvariant,
        }
    }

    fn propvariant_ptr(&self) -> *const PROPVARIANT {
        &**self.propvariant as *const PROPVARIANT
    }
}

// SAFETY: `OwnedActivationParams` owns immutable heap memory (never mutated after construction)
// whose `ManuallyDrop<PROPVARIANT>` does not run `PropVariantClear`; it is dropped only after
// Windows releases the COM completion handler.
unsafe impl Send for OwnedActivationParams {}
// SAFETY: `OwnedActivationParams` is read-only after construction.
unsafe impl Sync for OwnedActivationParams {}

#[implement(IActivateAudioInterfaceCompletionHandler)]
struct ProcessLoopbackActivator {
    done: ActivationSlot,
    _activation_params: OwnedActivationParams,
}

impl IActivateAudioInterfaceCompletionHandler_Impl for ProcessLoopbackActivator_Impl {
    fn ActivateCompleted(
        &self,
        activateoperation: Ref<'_, IActivateAudioInterfaceAsyncOperation>,
    ) -> windows_core::Result<()> {
        let res = (|| -> windows_core::Result<SendAudioClient> {
            let op = activateoperation.ok()?;
            let mut hr = windows_core::HRESULT(0);
            let mut iface = None;
            // SAFETY: Querying completion result from the async activation operation.
            unsafe { op.GetActivateResult(&mut hr, &mut iface)? };
            hr.ok()?;
            let unk = iface.ok_or_else(|| windows_core::Error::from(E_FAIL))?;
            unk.cast::<IAudioClient>().map(SendAudioClient)
        })();
        let (lock, cvar) = &*self.done;
        if let Ok(mut guard) = lock.lock() {
            *guard = Some(res);
            cvar.notify_all();
        }
        Ok(())
    }
}

fn activate_process_loopback_client(wow_pid: u32) -> Result<IAudioClient, String> {
    if wow_pid == 0 {
        return Err("No Wow.exe PID available for process loopback.".to_string());
    }
    let activation_params = OwnedActivationParams::new(wow_pid);
    let pv_ptr = activation_params.propvariant_ptr();

    let done: ActivationSlot = Arc::new((Mutex::new(None), Condvar::new()));
    let handler: IActivateAudioInterfaceCompletionHandler = ProcessLoopbackActivator {
        done: Arc::clone(&done),
        _activation_params: activation_params,
    }
    .into();

    // SAFETY: `pv_ptr` points to heap-allocated `PROPVARIANT` + `AUDIOCLIENT_ACTIVATION_PARAMS`
    // owned by `handler` (retained by Windows COM refcount until after `ActivateCompleted`), so
    // the pointers stay valid even if the 3 s wait below times out before Windows completes.
    let _op = unsafe {
        ActivateAudioInterfaceAsync(
            VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK,
            &IAudioClient::IID,
            Some(pv_ptr),
            &handler,
        )
    }
    .map_err(|e| format!("ActivateAudioInterfaceAsync failed: {e}"))?;

    let (lock, cvar) = &*done;
    let mut guard = lock.lock().map_err(|_| "mutex poisoned".to_string())?;
    let wait_res = cvar
        .wait_timeout_while(guard, Duration::from_secs(3), |g| g.is_none())
        .map_err(|_| "condvar poisoned".to_string())?;
    guard = wait_res.0;
    match guard.take() {
        Some(Ok(client)) => Ok(client.0),
        Some(Err(e)) => Err(format!("Process loopback activation failed: {e}")),
        None => Err("Process loopback activation timed out.".to_string()),
    }
}

fn activate_system_loopback_client() -> Result<IAudioClient, String> {
    // SAFETY: Activating default render endpoint `IAudioClient` for system loopback capture.
    unsafe {
        let enumerator: IMMDeviceEnumerator =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)
                .map_err(|e| format!("MMDeviceEnumerator failed: {e}"))?;
        let device = enumerator
            .GetDefaultAudioEndpoint(eRender, eConsole)
            .map_err(|e| format!("GetDefaultAudioEndpoint failed: {e}"))?;
        device
            .Activate::<IAudioClient>(CLSCTX_ALL, None)
            .map_err(|e| format!("IMMDevice::Activate(IAudioClient) failed: {e}"))
    }
}

fn init_loopback_capture(client: &IAudioClient) -> Result<IAudioCaptureClient, String> {
    // Explicit 48 kHz 2ch 16-bit PCM WAVEFORMATEX (required for Process Loopback where GetMixFormat is unsupported, G4).
    let wfx = WAVEFORMATEX {
        wFormatTag: WAVE_FORMAT_PCM as u16,
        nChannels: AUDIO_CHANNELS,
        nSamplesPerSec: AUDIO_SAMPLE_RATE,
        nAvgBytesPerSec: AUDIO_AVG_BYTES_PER_SEC,
        nBlockAlign: AUDIO_BLOCK_ALIGN,
        wBitsPerSample: AUDIO_BITS_PER_SAMPLE,
        cbSize: 0,
    };
    let flags = AUDCLNT_STREAMFLAGS_LOOPBACK
        | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM
        | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY;
    // SAFETY: Initializing shared-mode WASAPI loopback with explicit stack `WAVEFORMATEX` and auto-conversion.
    unsafe {
        client
            .Initialize(AUDCLNT_SHAREMODE_SHARED, flags, 1_000_000, 0, &wfx, None)
            .map_err(|e| format!("IAudioClient::Initialize failed: {e}"))?;
        let capture = client
            .GetService::<IAudioCaptureClient>()
            .map_err(|e| format!("GetService(IAudioCaptureClient) failed: {e}"))?;
        client
            .Start()
            .map_err(|e| format!("IAudioClient::Start failed: {e}"))?;
        Ok(capture)
    }
}

/// Tracks silent gaps on system WASAPI loopback endpoints (`F1`).
///
/// Windows system loopback delivers zero packets while no application is actively rendering audio
/// to the default endpoint, which can stall Media Foundation's `IMFSinkWriter` muxer waiting for
/// an audio stream timestamp. Once `silence_threshold` (2 silence chunks) elapses without a real
/// packet, this tracker paces synthetic silent PCM chunks every `chunk_interval` without spamming
/// silence while real packets are arriving.
struct SilenceCadenceTracker {
    silence_threshold: Duration,
    chunk_interval: Duration,
    last_packet_at: Instant,
    last_silence_emit_at: Option<Instant>,
}

impl SilenceCadenceTracker {
    fn new(now: Instant, silence_threshold: Duration, chunk_interval: Duration) -> Self {
        Self {
            silence_threshold,
            chunk_interval,
            last_packet_at: now,
            last_silence_emit_at: None,
        }
    }

    fn on_real_packet(&mut self, now: Instant) {
        self.last_packet_at = now;
        self.last_silence_emit_at = None;
    }

    fn should_emit_silence(&mut self, now: Instant) -> bool {
        if now.saturating_duration_since(self.last_packet_at) < self.silence_threshold {
            return false;
        }
        match self.last_silence_emit_at {
            None => {
                self.last_silence_emit_at = Some(now);
                true
            }
            Some(prev) if now.saturating_duration_since(prev) >= self.chunk_interval => {
                self.last_silence_emit_at = Some(now);
                true
            }
            Some(_) => false,
        }
    }
}

fn run_audio_thread(
    requested_mode: RecordingAudioMode,
    target_pid: Option<u32>,
    stop_flag: Arc<AtomicBool>,
    tx: Sender<AudioPacket>,
    sink: CaptureSink,
    resolved_mode_tx: Sender<String>,
) {
    let _com = ComGuard::init_mta();

    let (client_opt, resolved_mode) = match requested_mode {
        RecordingAudioMode::Off => {
            let _ = resolved_mode_tx.send("off".to_string());
            return;
        }
        RecordingAudioMode::GameOnly => {
            let proc_res = target_pid
                .ok_or_else(|| "Wow.exe not found for game-only audio".to_string())
                .and_then(|pid| {
                    let client = activate_process_loopback_client(pid)?;
                    let capture = init_loopback_capture(&client)?;
                    Ok((client, capture))
                });
            match proc_res {
                Ok(pair) => (Some(pair), "game".to_string()),
                Err(reason) => {
                    sink.emit_warning(format!(
                        "WoW Game Audio unavailable ({reason}); falling back to System Audio."
                    ));
                    match activate_system_loopback_client()
                        .and_then(|c| init_loopback_capture(&c).map(|cap| (c, cap)))
                    {
                        Ok(pair) => (Some(pair), "system".to_string()),
                        Err(_) => (None, "system".to_string()),
                    }
                }
            }
        }
        RecordingAudioMode::System => {
            match activate_system_loopback_client()
                .and_then(|c| init_loopback_capture(&c).map(|cap| (c, cap)))
            {
                Ok(pair) => (Some(pair), "system".to_string()),
                Err(_) => (None, "system".to_string()),
            }
        }
    };

    let is_system_loopback = resolved_mode == "system";
    let _ = resolved_mode_tx.send(resolved_mode);

    let mut active = client_opt;
    let silence_bytes = vec![0u8; AUDIO_SILENCE_FRAMES * usize::from(AUDIO_BLOCK_ALIGN)];
    let mut silence_cadence = SilenceCadenceTracker::new(
        Instant::now(),
        Duration::from_millis(AUDIO_SILENCE_CHUNK_MS * 2),
        Duration::from_millis(AUDIO_SILENCE_CHUNK_MS),
    );

    while !stop_flag.load(Ordering::Relaxed) {
        if let Some((ref client, ref capture)) = active {
            let mut got_packet = false;
            let mut invalidated = false;
            loop {
                // SAFETY: Standard WASAPI `GetNextPacketSize` / `GetBuffer` / `ReleaseBuffer` loop.
                let next_frames = match unsafe { capture.GetNextPacketSize() } {
                    Ok(n) => n,
                    Err(e) if e.code() == AUDCLNT_E_DEVICE_INVALIDATED => {
                        invalidated = true;
                        break;
                    }
                    Err(_) => break,
                };
                if next_frames == 0 {
                    break;
                }
                let mut data_ptr: *mut u8 = std::ptr::null_mut();
                let mut num_frames = 0u32;
                let mut flags = 0u32;
                // SAFETY: Borrowing WASAPI capture buffer and immediately copying then releasing.
                let get_res = unsafe {
                    capture.GetBuffer(&mut data_ptr, &mut num_frames, &mut flags, None, None)
                };
                match get_res {
                    Ok(()) => {
                        let byte_len = (num_frames as usize) * usize::from(AUDIO_BLOCK_ALIGN);
                        let qpc = query_qpc();
                        let pcm = if data_ptr.is_null() || (flags & 0x2) != 0 {
                            // AUDCLNT_BUFFERFLAGS_SILENT (0x2)
                            vec![0u8; byte_len]
                        } else {
                            // SAFETY: `data_ptr` is valid for `byte_len` bytes until `ReleaseBuffer`.
                            unsafe { std::slice::from_raw_parts(data_ptr, byte_len) }.to_vec()
                        };
                        // SAFETY: Paired with `GetBuffer` above.
                        let _ = unsafe { capture.ReleaseBuffer(num_frames) };
                        let _ = tx.send(AudioPacket { qpc, pcm });
                        got_packet = true;
                    }
                    Err(e) if e.code() == AUDCLNT_E_DEVICE_INVALIDATED => {
                        invalidated = true;
                        break;
                    }
                    Err(_) => break,
                }
            }
            if invalidated {
                // Device disconnected or format changed -> stop old client and fall back to silence fill (G4).
                // SAFETY: Stopping invalidated audio client cleanly.
                let _ = unsafe { client.Stop() };
                active = None;
                sink.emit_warning(
                    "Audio device disconnected during recording; filling silent audio to preserve video."
                        .to_string(),
                );
            } else if got_packet {
                silence_cadence.on_real_packet(Instant::now());
            } else {
                // F1: System WASAPI loopback produces zero packets while the default render
                // endpoint is silent; emit paced silent PCM after ~2 chunks so Media Foundation's
                // Sink Writer never stalls waiting for an audio timestamp.
                if is_system_loopback && silence_cadence.should_emit_silence(Instant::now()) {
                    let _ = tx.send(AudioPacket {
                        qpc: query_qpc(),
                        pcm: silence_bytes.clone(),
                    });
                }
                thread::sleep(Duration::from_millis(10));
            }
        } else {
            // Audio disconnected or unavailable: emit silent PCM matching monotonic clock (G4).
            let _ = tx.send(AudioPacket {
                qpc: query_qpc(),
                pcm: silence_bytes.clone(),
            });
            thread::sleep(Duration::from_millis(AUDIO_SILENCE_CHUNK_MS));
        }
    }

    if let Some((client, _)) = active {
        // SAFETY: Stopping WASAPI audio client on thread shutdown.
        let _ = unsafe { client.Stop() };
    }
}

fn primary_dxgi_adapter_name() -> Option<String> {
    // SAFETY: Read-only DXGI adapter enumeration.
    unsafe {
        let factory: IDXGIFactory1 = CreateDXGIFactory1().ok()?;
        let adapter = factory.EnumAdapters1(0).ok()?;
        let desc = adapter.GetDesc1().ok()?;
        let end = desc
            .Description
            .iter()
            .position(|&c| c == 0)
            .unwrap_or(desc.Description.len());
        let name = String::from_utf16_lossy(&desc.Description[..end]);
        (!name.trim().is_empty()).then_some(name)
    }
}

fn has_hardware_h264_encoder() -> bool {
    let _com = ComGuard::init_mta();
    let Ok(_mf) = MfGuard::startup() else {
        return false;
    };
    let out_info = MFT_REGISTER_TYPE_INFO {
        guidMajorType: MFMediaType_Video,
        guidSubtype: MFVideoFormat_H264,
    };
    let mut activates: *mut Option<IMFActivate> = std::ptr::null_mut();
    let mut count = 0u32;
    // SAFETY: Enumerating hardware H.264 MFTs and freeing the returned COM array cleanly.
    let res = unsafe {
        MFTEnumEx(
            MFT_CATEGORY_VIDEO_ENCODER,
            MFT_ENUM_FLAG_HARDWARE | MFT_ENUM_FLAG_SORTANDFILTER,
            None,
            Some(&out_info),
            &mut activates,
            &mut count,
        )
    };
    if !activates.is_null() {
        // SAFETY: Drop each `Option<IMFActivate>` returned by `MFTEnumEx` and free the COM array.
        unsafe {
            for i in 0..(count as usize) {
                std::ptr::drop_in_place(activates.add(i));
            }
            CoTaskMemFree(Some(activates.cast()));
        }
    }
    res.is_ok() && count > 0
}

/// Compute an aspect-preserving letterboxed destination `RECT` inside `(dst_w, dst_h)` so odd
/// window dimensions or ultrawide aspect ratios never distort or crash the mod-16 NV12 encoder.
pub fn letterbox_rect(src_w: u32, src_h: u32, dst_w: u32, dst_h: u32) -> RECT {
    if src_w == 0 || src_h == 0 || dst_w == 0 || dst_h == 0 {
        return RECT {
            left: 0,
            top: 0,
            right: dst_w as i32,
            bottom: dst_h as i32,
        };
    }
    let src_lhs = u64::from(src_w) * u64::from(dst_h);
    let dst_rhs = u64::from(dst_w) * u64::from(src_h);
    let (fit_w, fit_h) = if src_lhs >= dst_rhs {
        // Source is wider than or equal to target: fit width, letterbox top/bottom.
        let h =
            ((u64::from(dst_w) * u64::from(src_h)) / u64::from(src_w)).clamp(2, u64::from(dst_h));
        (dst_w, (h as u32) & !1)
    } else {
        // Source is taller than target: fit height, pillarbox left/right.
        let w =
            ((u64::from(dst_h) * u64::from(src_w)) / u64::from(src_h)).clamp(2, u64::from(dst_w));
        ((w as u32) & !1, dst_h)
    };
    let left = ((dst_w.saturating_sub(fit_w)) / 2) & !1;
    let top = ((dst_h.saturating_sub(fit_h)) / 2) & !1;
    RECT {
        left: left as i32,
        top: top as i32,
        right: (left + fit_w) as i32,
        bottom: (top + fit_h) as i32,
    }
}

/// Convert monotonic QPC timestamp to 100-ns Media Foundation units relative to `qpc_zero`.
/// Returns `None` when `qpc < qpc_zero` so pre-frame-0 audio packets never produce negative PTS (`G4`).
pub fn compute_pts_hns(qpc: i64, qpc_zero: i64, qpc_freq: i64) -> Option<i64> {
    if qpc_freq <= 0 || qpc < qpc_zero {
        return None;
    }
    let delta = i128::from(qpc - qpc_zero);
    let hns = (delta * 10_000_000) / i128::from(qpc_freq);
    i64::try_from(hns).ok()
}

fn pack_u64(hi: u32, lo: u32) -> u64 {
    (u64::from(hi) << 32) | u64::from(lo)
}

fn query_qpc() -> i64 {
    let mut val = 0i64;
    // SAFETY: `QueryPerformanceCounter` writes to a valid stack `i64`.
    let _ = unsafe { QueryPerformanceCounter(&mut val) };
    val
}

fn query_qpc_freq() -> i64 {
    let mut val = 0i64;
    // SAFETY: `QueryPerformanceFrequency` writes to a valid stack `i64`.
    let _ = unsafe { QueryPerformanceFrequency(&mut val) };
    val
}

fn now_utc_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn to_wide_null(s: &OsStr) -> Vec<u16> {
    s.encode_wide().chain(std::iter::once(0)).collect()
}

// Keep unused `GUID` import clean if only `Interface::IID` is used.
const _: fn() -> GUID = || IAudioClient::IID;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn win_letterbox_and_pre_frame0_pts_guards() {
        // Exact 16:9 fills frame cleanly.
        let r16_9 = letterbox_rect(2560, 1440, 1920, 1080);
        assert_eq!(
            (r16_9.left, r16_9.top, r16_9.right, r16_9.bottom),
            (0, 0, 1920, 1080)
        );

        // Odd window size (1365x767) stays even-aligned inside 1280x720.
        let r_odd = letterbox_rect(1365, 767, 1280, 720);
        assert!(r_odd.left >= 0 && r_odd.top >= 0 && r_odd.right <= 1280 && r_odd.bottom <= 720);
        assert_eq!((r_odd.right - r_odd.left) % 2, 0);
        assert_eq!((r_odd.bottom - r_odd.top) % 2, 0);

        // Ultrawide 21:9 letterboxes top & bottom symmetrically.
        let r_uw = letterbox_rect(3440, 1440, 1920, 1080);
        assert_eq!(r_uw.left, 0);
        assert_eq!(r_uw.right, 1920);
        assert!(r_uw.top > 0 && r_uw.bottom < 1080);

        // Pre-frame0 QPC strictly returns None (never submits negative PTS to IMFSinkWriter).
        assert_eq!(compute_pts_hns(999, 1_000, 10_000_000), None);
        assert_eq!(compute_pts_hns(1_000, 1_000, 10_000_000), Some(0));
        assert_eq!(
            compute_pts_hns(11_000_000, 1_000_000, 10_000_000),
            Some(10_000_000)
        );
    }

    #[test]
    fn win_process_liveness_disk_probe_and_videos_folder() {
        let wf = WinWindowFinder;
        assert!(wf.is_pid_alive(std::process::id()));
        assert!(!wf.is_pid_alive(0));

        let dp = WinDiskSpaceProbe;
        let tmp = std::env::temp_dir();
        assert!(
            dp.free_bytes(&tmp).is_some_and(|b| b > 0),
            "GetDiskFreeSpaceExW should report positive free bytes on temp drive"
        );
        // Non-existent child dir walks up to existing parent cleanly.
        assert!(dp.free_bytes(&tmp.join("non_existent_child_959")).is_some());

        // SHGetKnownFolderPath(FOLDERID_Videos) resolves cleanly on Windows.
        assert!(videos_folder().is_some());
    }

    #[test]
    fn f1_system_audio_silence_cadence_emits_after_threshold_and_never_spams_during_packets() {
        let t0 = Instant::now();
        let threshold = Duration::from_millis(AUDIO_SILENCE_CHUNK_MS * 2); // 40 ms
        let interval = Duration::from_millis(AUDIO_SILENCE_CHUNK_MS); // 20 ms
        let mut tracker = SilenceCadenceTracker::new(t0, threshold, interval);

        // Active stream: packets arriving every 20 ms never trigger synthetic silence.
        assert!(!tracker.should_emit_silence(t0 + Duration::from_millis(10)));
        assert!(!tracker.should_emit_silence(t0 + Duration::from_millis(30)));
        tracker.on_real_packet(t0 + Duration::from_millis(30));
        assert!(!tracker.should_emit_silence(t0 + Duration::from_millis(60)));
        assert!(!tracker.should_emit_silence(t0 + Duration::from_millis(69)));

        // Once silence reaches the 2-chunk threshold (40 ms after last packet at t0+30ms -> t0+70ms),
        // synthetic silence is emitted, then paced strictly at chunk_interval (20 ms).
        assert!(tracker.should_emit_silence(t0 + Duration::from_millis(70)));
        assert!(
            !tracker.should_emit_silence(t0 + Duration::from_millis(80)),
            "must not spam silence before chunk_interval elapses"
        );
        assert!(tracker.should_emit_silence(t0 + Duration::from_millis(90)));
        assert!(!tracker.should_emit_silence(t0 + Duration::from_millis(100)));
        assert!(tracker.should_emit_silence(t0 + Duration::from_millis(110)));

        // Resuming real packets immediately suppresses silence until another 40 ms quiet gap.
        tracker.on_real_packet(t0 + Duration::from_millis(115));
        assert!(!tracker.should_emit_silence(t0 + Duration::from_millis(135)));
        assert!(!tracker.should_emit_silence(t0 + Duration::from_millis(154)));
        assert!(tracker.should_emit_silence(t0 + Duration::from_millis(155)));
    }

    #[test]
    fn n5_owned_activation_params_keeps_stable_heap_addresses_across_moves() {
        let params = OwnedActivationParams::new(4242);
        let pv_before = params.propvariant_ptr();
        // SAFETY: `pv_before` points to a valid `VT_BLOB` `PROPVARIANT` owned by `params`.
        let blob_before = unsafe { (&*pv_before).Anonymous.Anonymous.Anonymous.blob.pBlobData };
        assert!(!pv_before.is_null());
        assert!(!blob_before.is_null());

        // Moving `OwnedActivationParams` into a boxed holder (mirroring COM handler move)
        // keeps both the `PROPVARIANT` and `AUDIOCLIENT_ACTIVATION_PARAMS` heap pointers stable.
        let moved = Box::new(params);
        let pv_after = moved.propvariant_ptr();
        // SAFETY: `pv_after` points to the same heap-pinned `VT_BLOB` `PROPVARIANT` owned by `moved`.
        let blob_after = unsafe { (&*pv_after).Anonymous.Anonymous.Anonymous.blob.pBlobData };
        assert_eq!(pv_before, pv_after);
        assert_eq!(blob_before, blob_after);
        drop(moved);
    }

    #[test]
    #[ignore = "Requires interactive Windows desktop GPU (WGC + Media Foundation HW H.264)"]
    fn win_native_capture_hardware_smoke_test_produces_valid_mp4_for_probe() {
        let dir =
            std::env::temp_dir().join(format!("nem_pvp_coach_hw_smoke_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let part_path = dir.join(".recording-smoke.mp4.part");
        let mp4_path = dir.join("smoke.mp4");

        let backend = WinNativeCaptureBackend;
        let cap = backend.capability();
        assert!(
            cap.is_supported(),
            "expected supported Windows capability, got {cap:?}"
        );

        let session = backend
            .start(
                CaptureConfig {
                    output_part_path: part_path.clone(),
                    preset: RecordingPreset::P720Fps60,
                    audio_mode: RecordingAudioMode::Off,
                    target_window: None, // Primary Monitor fallback
                },
                CaptureSink::default(),
            )
            .expect("start WGC + MF capture session");

        thread::sleep(Duration::from_millis(1_500));
        let res = session.stop().expect("finalize MP4");
        assert!(
            res.duration_s >= 0.5,
            "expected >= 0.5s duration, got {}",
            res.duration_s
        );
        std::fs::rename(&part_path, &mp4_path).unwrap();

        let probed = engine::local_replays::probe_mp4_duration_ms(&mp4_path);
        assert!(
            probed.is_some_and(|ms| ms >= 500),
            "probe_mp4_duration_ms must read valid moov/mvhd duration, got {probed:?}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
