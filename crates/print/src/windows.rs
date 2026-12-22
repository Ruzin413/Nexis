//! The printing functions of Windows, each in a safe function that checks
//! its result. The only file of Nexis with unsafe code.

use std::ffi::c_void;
use std::path::Path;
use std::ptr::{null, null_mut};

use crate::devmode::{DevMode, LEAST};
use crate::{Abilities, Error, Paper, Settings, Sheet, Surface};

type Handle = *mut c_void;

#[repr(C)]
struct PrinterInfo4 {
    name: *const u16,
    server: *const u16,
    attributes: u32,
}

#[repr(C)]
struct DocInfo {
    size: i32,
    name: *const u16,
    output: *const u16,
    datatype: *const u16,
    kind: u32,
}

#[repr(C)]
struct BitmapInfo {
    size: u32,
    width: i32,
    height: i32,
    planes: u16,
    bits: u16,
    compression: u32,
    image: u32,
    across_per_meter: i32,
    down_per_meter: i32,
    used: u32,
    important: u32,
    colors: u32,
}

#[link(name = "winspool.drv", kind = "raw-dylib", modifiers = "+verbatim")]
unsafe extern "system" {
    fn EnumPrintersW(
        flags: u32,
        name: *const u16,
        level: u32,
        buffer: *mut u8,
        length: u32,
        needed: *mut u32,
        returned: *mut u32,
    ) -> i32;
    fn GetDefaultPrinterW(buffer: *mut u16, length: *mut u32) -> i32;
    fn OpenPrinterW(name: *const u16, printer: *mut Handle, defaults: *const c_void) -> i32;
    fn ClosePrinter(printer: Handle) -> i32;
    fn DocumentPropertiesW(
        window: Handle,
        printer: Handle,
        name: *const u16,
        out: *mut u32,
        given: *const u32,
        mode: u32,
    ) -> i32;
    fn DeviceCapabilitiesW(
        name: *const u16,
        port: *const u16,
        what: u16,
        out: *mut u16,
        mode: *const u32,
    ) -> i32;
}

#[link(name = "gdi32.dll", kind = "raw-dylib", modifiers = "+verbatim")]
unsafe extern "system" {
    fn CreateDCW(
        driver: *const u16,
        name: *const u16,
        port: *const u16,
        mode: *const u32,
    ) -> Handle;
    fn ResetDCW(dc: Handle, mode: *const u32) -> Handle;
    fn DeleteDC(dc: Handle) -> i32;
    fn GetDeviceCaps(dc: Handle, what: i32) -> i32;
    fn StartDocW(dc: Handle, info: *const DocInfo) -> i32;
    fn StartPage(dc: Handle) -> i32;
    fn EndPage(dc: Handle) -> i32;
    fn EndDoc(dc: Handle) -> i32;
    fn AbortDoc(dc: Handle) -> i32;
    #[allow(clippy::too_many_arguments)]
    fn StretchDIBits(
        dc: Handle,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
        from_x: i32,
        from_y: i32,
        from_width: i32,
        from_height: i32,
        bits: *const u8,
        info: *const BitmapInfo,
        usage: u32,
        operation: u32,
    ) -> i32;
}

/// More than any driver asks for.
const MOST_BYTES: usize = 4 << 20;
const MOST_PAPERS: usize = 4096;

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().filter(|c| *c != 0).chain([0]).collect()
}

fn text(units: &[u16]) -> String {
    let end = units.iter().position(|c| *c == 0).unwrap_or(units.len());
    String::from_utf16_lossy(&units[..end])
}

/// The names of the printers this user can use.
pub fn printers() -> Vec<String> {
    // Local ones, and those of other computers that were added here.
    const FLAGS: u32 = 2 | 4;
    let (mut needed, mut count) = (0u32, 0u32);
    // SAFETY: with no buffer only the two numbers are written.
    unsafe { EnumPrintersW(FLAGS, null(), 4, null_mut(), 0, &mut needed, &mut count) };
    if needed == 0 || needed as usize > MOST_BYTES {
        return Vec::new();
    }
    let mut buffer = vec![0u64; (needed as usize).div_ceil(8)];
    let length = (buffer.len() * 8) as u32;
    // SAFETY: the buffer is as long as said, and aligned for the pointers
    // in it.
    let done = unsafe {
        EnumPrintersW(
            FLAGS,
            null(),
            4,
            buffer.as_mut_ptr().cast(),
            length,
            &mut needed,
            &mut count,
        )
    };
    let most = buffer.len() * 8 / size_of::<PrinterInfo4>();
    if done == 0 || count as usize > most {
        return Vec::new();
    }
    // SAFETY: Windows filled `count` entries at the start of the buffer, and
    // that many fit.
    let entries: &[PrinterInfo4] =
        unsafe { std::slice::from_raw_parts(buffer.as_ptr().cast(), count as usize) };
    // The names lie behind them in the same buffer.
    // SAFETY: the same memory seen as numbers of two bytes.
    let units: &[u16] =
        unsafe { std::slice::from_raw_parts(buffer.as_ptr().cast(), buffer.len() * 4) };
    let start = buffer.as_ptr() as usize;
    entries
        .iter()
        .filter_map(|e| {
            let at = (e.name as usize).checked_sub(start)? / 2;
            Some(text(units.get(at..)?))
        })
        .filter(|name| !name.is_empty())
        .collect()
}

pub fn default_printer() -> Option<String> {
    let mut buffer = [0u16; 512];
    let mut length = buffer.len() as u32;
    // SAFETY: the buffer is as long as said.
    let done = unsafe { GetDefaultPrinterW(buffer.as_mut_ptr(), &mut length) };
    Some(text(&buffer)).filter(|name| done != 0 && !name.is_empty())
}

/// An open printer.
struct Opened {
    printer: Handle,
    name: Vec<u16>,
}

impl Opened {
    fn new(name: &str) -> Result<Opened, Error> {
        let wide = wide(name);
        let mut printer = null_mut();
        // SAFETY: the name ends with 0, and the handle is only used when
        // the call succeeded.
        let done = unsafe { OpenPrinterW(wide.as_ptr(), &mut printer, null()) };
        if done == 0 || printer.is_null() {
            return Err(Error::NoPrinter(name.to_owned()));
        }
        Ok(Opened {
            printer,
            name: wide,
        })
    }

    /// How long the settings of this printer are.
    fn length(&self) -> Result<usize, Error> {
        // SAFETY: mode 0 writes nothing and gives the length.
        let length = unsafe {
            DocumentPropertiesW(
                null_mut(),
                self.printer,
                self.name.as_ptr(),
                null_mut(),
                null(),
                0,
            )
        };
        usize::try_from(length)
            .ok()
            .filter(|l| (LEAST..MOST_BYTES).contains(l))
            .ok_or(Error::Refused)
    }

    /// The settings of the user, changed by `given`.
    fn settings(&self, given: Option<&DevMode>) -> Result<DevMode, Error> {
        const OUT: u32 = 2;
        const IN: u32 = 8;
        let mut out = DevMode::new(self.length()?);
        let mode = if given.is_some() { OUT | IN } else { OUT };
        // SAFETY: `out` is as long as the driver asked for; `given` came
        // from this driver and its lengths were checked.
        let done = unsafe {
            DocumentPropertiesW(
                null_mut(),
                self.printer,
                self.name.as_ptr(),
                out.as_mut_ptr(),
                given.map_or(null(), DevMode::as_ptr),
                mode,
            )
        };
        if done < 0 || !out.is_whole() {
            return Err(Error::Refused);
        }
        Ok(out)
    }

    /// A number, or a list of `each` units per entry.
    fn number(&self, what: u16) -> Option<usize> {
        // SAFETY: without a buffer only the number comes back.
        let n =
            unsafe { DeviceCapabilitiesW(self.name.as_ptr(), null(), what, null_mut(), null()) };
        usize::try_from(n).ok()
    }

    fn list(&self, what: u16, each: usize) -> Vec<u16> {
        let Some(count) = self.number(what).filter(|n| (1..=MOST_PAPERS).contains(n)) else {
            return Vec::new();
        };
        // Papers can be added in between; room for some more.
        let mut out = vec![0u16; (count + 64) * each];
        // SAFETY: there is room for more entries than Windows just counted.
        let n = unsafe {
            DeviceCapabilitiesW(self.name.as_ptr(), null(), what, out.as_mut_ptr(), null())
        };
        let n = usize::try_from(n).unwrap_or(0).min(count);
        out.truncate(n * each);
        out
    }
}

impl Drop for Opened {
    fn drop(&mut self) {
        // SAFETY: opened in `new`, and closed only here.
        unsafe { ClosePrinter(self.printer) };
    }
}

/// What a printer can do. It may take a moment, for some drivers ask the
/// printer.
pub fn abilities(printer: &str) -> Result<Abilities, Error> {
    let p = Opened::new(printer)?;
    let codes = p.list(2, 1);
    // Width and height as two numbers of four bytes, in tenths of a
    // millimeter.
    let sizes = p.list(3, 4);
    let names = p.list(16, 64);
    let papers = codes
        .iter()
        .zip(sizes.as_chunks::<4>().0)
        .zip(names.as_chunks::<64>().0)
        .map(|((&code, size), name)| {
            let points = |low: u16, high: u16| {
                (u32::from(low) | u32::from(high) << 16) as f32 / 254.0 * 72.0
            };
            Paper {
                code,
                name: text(name),
                width: points(size[0], size[1]),
                height: points(size[2], size[3]),
            }
        })
        .filter(|p| p.width > 0.0 && p.height > 0.0 && !p.name.is_empty())
        .collect();
    Ok(Abilities {
        papers,
        paper: p.settings(None)?.paper(),
        both_sides: p.number(7) == Some(1),
        color: p.number(32) == Some(1),
        copies: p.number(18).unwrap_or(1).clamp(1, 9999) as u32,
    })
}

/// A job being printed. Dropped before [`Job::finish`], it is taken back.
/// Use it on one thread.
pub struct Job {
    dc: Handle,
    printer: Opened,
    mode: DevMode,
    sheet: Option<Sheet>,
    surface: Surface,
    is_open: bool,
}

impl Job {
    /// Starts a job. With a printer that writes files and no
    /// [`Settings::output`], Windows asks for a name.
    pub fn start(settings: &Settings, first: &Sheet) -> Result<Job, Error> {
        let printer = Opened::new(&settings.printer)?;
        let mut mode = printer.settings(None)?;
        mode.apply(settings);
        mode.apply_sheet(first);
        let mode = printer.settings(Some(&mode))?;
        // SAFETY: the name ends with 0 and the settings are whole.
        let dc = unsafe { CreateDCW(null(), printer.name.as_ptr(), null(), mode.as_ptr()) };
        if dc.is_null() {
            return Err(Error::NoPrinter(settings.printer.clone()));
        }
        let mut job = Job {
            dc,
            printer,
            mode,
            sheet: Some(*first),
            surface: Surface::default(),
            is_open: false,
        };
        let title = wide(&settings.title);
        let output = settings.output.as_deref().map(Path::to_string_lossy);
        let output = output.map(|o| wide(&o));
        let info = DocInfo {
            size: size_of::<DocInfo>() as i32,
            name: title.as_ptr(),
            output: output.as_ref().map_or(null(), |o| o.as_ptr()),
            datatype: null(),
            kind: 0,
        };
        // SAFETY: the texts end with 0 and live until the call is over.
        if unsafe { StartDocW(job.dc, &info) } <= 0 {
            // The user closed the window that asks for a file name.
            return Err(Error::Cancelled);
        }
        job.is_open = true;
        Ok(job)
    }

    /// Starts a page and says how many pixels it has.
    pub fn start_page(&mut self, sheet: &Sheet) -> Result<Surface, Error> {
        if self.sheet != Some(*sheet) {
            let mut mode = self.mode.clone();
            mode.apply_sheet(sheet);
            self.mode = self.printer.settings(Some(&mode))?;
            // SAFETY: no page is open, and the settings are whole.
            if unsafe { ResetDCW(self.dc, self.mode.as_ptr()) }.is_null() {
                return Err(Error::Refused);
            }
            self.sheet = Some(*sheet);
        }
        // SAFETY: the job was started.
        if unsafe { StartPage(self.dc) } <= 0 {
            return Err(Error::Refused);
        }
        // SAFETY: only reads numbers of the open device.
        let caps = |what| unsafe { GetDeviceCaps(self.dc, what) }.max(0) as u32;
        self.surface = Surface {
            width: caps(110),
            height: caps(111),
            dpi: (caps(88), caps(90)),
            reach: (caps(112), caps(113), caps(8), caps(10)),
        };
        let s = &self.surface;
        match s.width > 0 && s.height > 0 && s.dpi.0 > 0 && s.dpi.1 > 0 {
            true => Ok(self.surface),
            false => Err(Error::Refused),
        }
    }

    /// Prints rows of the page from `top` on: blue, green, red and a byte
    /// that is not used for each pixel of the width of the paper.
    pub fn band(&mut self, top: u32, pixels: &[u8]) -> Result<(), Error> {
        let width = self.surface.width;
        let rows = pixels.len() / 4 / width.max(1) as usize;
        if rows == 0 || rows > 1 << 16 || width > 1 << 20 {
            return Ok(());
        }
        let rows = rows as i32;
        let info = BitmapInfo {
            size: 40,
            width: width as i32,
            // Negative: from the top.
            height: -rows,
            planes: 1,
            bits: 32,
            compression: 0,
            image: 0,
            across_per_meter: 0,
            down_per_meter: 0,
            used: 0,
            important: 0,
            colors: 0,
        };
        let (left, above, ..) = self.surface.reach;
        const COPY: u32 = 0x00CC_0020;
        // SAFETY: `pixels` holds `rows` rows of `width` pixels as `info`
        // says.
        let done = unsafe {
            StretchDIBits(
                self.dc,
                -(left as i32),
                top as i32 - above as i32,
                width as i32,
                rows,
                0,
                0,
                width as i32,
                rows,
                pixels.as_ptr(),
                &info,
                0,
                COPY,
            )
        };
        if done == 0 || done == -1 {
            return Err(Error::Refused);
        }
        Ok(())
    }

    pub fn end_page(&mut self) -> Result<(), Error> {
        // SAFETY: the device is open; without a page the call fails.
        match unsafe { EndPage(self.dc) } > 0 {
            true => Ok(()),
            false => Err(Error::Refused),
        }
    }

    /// Hands the job over.
    pub fn finish(mut self) -> Result<(), Error> {
        self.is_open = false;
        // SAFETY: the job was started and not ended before.
        match unsafe { EndDoc(self.dc) } > 0 {
            true => Ok(()),
            false => Err(Error::Refused),
        }
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        // SAFETY: created in `start`, and given back only here.
        unsafe {
            if self.is_open {
                AbortDoc(self.dc);
            }
            DeleteDC(self.dc);
        }
    }
}
