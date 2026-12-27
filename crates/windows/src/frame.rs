//! La barre de titre dessinée par l'interface, avec tout ce que Windows fait d'une vraie :
//! déplacer, ancrer, agrandir d'un double clic, menu du clic droit, dispositions de Windows 11.
//!
//! winit retire l'ancienne barre mais laisse la fenêtre sans bords ni poignée. On répond à sa
//! place quand Windows demande à quoi sert l'endroit sous la souris.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{
    DWMWA_BORDER_COLOR, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND, DWMWINDOWATTRIBUTE, DwmSetWindowAttribute,
};
use windows::Win32::Graphics::Gdi::ScreenToClient;
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::HiDpi::{GetDpiForWindow, GetSystemMetricsForDpi};
use windows::Win32::UI::Input::KeyboardAndMouse::{TME_LEAVE, TME_NONCLIENT, TRACKMOUSEEVENT, TrackMouseEvent};
use windows::Win32::UI::Shell::{
    ABM_GETSTATE, ABS_AUTOHIDE, APPBARDATA, DefSubclassProc, RemoveWindowSubclass, SHAppBarMessage, SetWindowSubclass,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnableMenuItem, GWL_STYLE, GetClientRect, GetSystemMenu, GetWindowLongPtrW, HTBOTTOM, HTBOTTOMLEFT, HTBOTTOMRIGHT, HTCAPTION, HTCLIENT,
    HTLEFT, HTMAXBUTTON, HTRIGHT, HTTOP, HTTOPLEFT, HTTOPRIGHT, IsZoomed, MF_BYCOMMAND, MF_ENABLED, MF_GRAYED, NCCALCSIZE_PARAMS,
    PostMessageW, SC_CLOSE, SC_MAXIMIZE, SC_MINIMIZE, SC_MOVE, SC_RESTORE, SC_SIZE, SM_CXPADDEDBORDER, SM_CXSIZEFRAME, SetMenuDefaultItem,
    TPM_RETURNCMD, TPM_RIGHTBUTTON, TrackPopupMenu, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_NCCALCSIZE, WM_NCDESTROY, WM_NCHITTEST,
    WM_NCLBUTTONDBLCLK, WM_NCLBUTTONDOWN, WM_NCLBUTTONUP, WM_NCMOUSELEAVE, WM_NCMOUSEMOVE, WM_NCRBUTTONDOWN, WM_NCRBUTTONUP, WM_SYSCOMMAND,
    WS_THICKFRAME,
};

use crate::zones::{Hit, Zones};

const SUBCLASS: usize = 0x756e_6974;

/// Les zones que l'interface met à jour, partagées avec la fenêtre. Tout se passe sur le même fil.
#[derive(Debug, Clone)]
pub struct Frame(Rc<RefCell<Zones>>);

impl Frame {
    /// Prend en charge une fenêtre créée sans décorations, sur le fil qui l'a créée. `border` : rouge, vert, bleu du liseré.
    pub fn install(window: &impl HasWindowHandle, border: [u8; 3]) -> windows::core::Result<Self> {
        let failed = || windows::core::Error::from(windows::Win32::Foundation::E_HANDLE);
        let RawWindowHandle::Win32(handle) = window.window_handle().map_err(|_| failed())?.as_raw() else { return Err(failed()) };
        let window = HWND(handle.hwnd.get() as *mut _);
        let zones = Rc::new(RefCell::default());
        let data = Box::into_raw(Box::new(Title { zones: Rc::clone(&zones), over: Cell::new(false) }));
        // SAFETY: `data` reste valable jusqu'à WM_NCDESTROY, où `procedure` le reprend.
        if !unsafe { SetWindowSubclass(window, Some(procedure), SUBCLASS, data as usize) }.as_bool() {
            // SAFETY: Windows a refusé `data`, personne d'autre ne le connaît.
            drop(unsafe { Box::from_raw(data) });
            return Err(windows::core::Error::from_thread());
        }
        // Windows 10 refuse ces deux réglages, et s'en passe.
        let [red, green, blue] = border.map(u32::from);
        decorate(window, DWMWA_BORDER_COLOR, &COLORREF(blue << 16 | green << 8 | red));
        decorate(window, DWMWA_WINDOW_CORNER_PREFERENCE, &DWMWCP_ROUND);
        Ok(Self(zones))
    }

    pub fn update(&self, zones: Zones) {
        self.0.replace(zones);
    }
}

fn decorate<T>(window: HWND, attribute: DWMWINDOWATTRIBUTE, value: &T) {
    let size = u32::try_from(size_of::<T>()).unwrap_or(0);
    // SAFETY: Windows lit `size` octets de `value`, le temps de l'appel.
    let _ = unsafe { DwmSetWindowAttribute(window, attribute, std::ptr::from_ref(value).cast(), size) };
}

struct Title {
    zones: Rc<RefCell<Zones>>,
    /// La souris est sur le bouton qui agrandit, que Windows croit hors de l'interface.
    over: Cell<bool>,
}

impl Title {
    fn hit(&self, window: HWND, (x, y): (i32, i32)) -> Hit {
        let mut size = RECT::default();
        // SAFETY: simples lectures ; tout reste à zéro si la fenêtre n'existe plus.
        let border = unsafe {
            let _ = GetClientRect(window, &raw mut size);
            if resizable(window) && !IsZoomed(window).as_bool() {
                let dpi = GetDpiForWindow(window).max(96);
                GetSystemMetricsForDpi(SM_CXSIZEFRAME, dpi) + GetSystemMetricsForDpi(SM_CXPADDEDBORDER, dpi)
            } else {
                0
            }
        };
        self.zones.borrow().hit((x, y), (size.right, size.bottom), border)
    }
}

/// Faux en plein écran, où winit retire les bords.
fn resizable(window: HWND) -> bool {
    // SAFETY: simple lecture ; zéro si la fenêtre n'existe plus.
    let style = unsafe { GetWindowLongPtrW(window, GWL_STYLE) };
    style & WS_THICKFRAME.0 as isize != 0
}

/// Coordonnées signées : un écran peut se trouver à gauche du premier.
fn point(long: LPARAM) -> (i32, i32) {
    let half = |bits: isize| i32::from(bits as u16 as i16);
    (half(long.0), half(long.0 >> 16))
}

fn inside(window: HWND, long: LPARAM) -> (i32, i32) {
    let (x, y) = point(long);
    let mut point = POINT { x, y };
    // SAFETY: `point` est à nous.
    let _ = unsafe { ScreenToClient(window, &raw mut point) };
    (point.x, point.y)
}

fn code(hit: Hit) -> u32 {
    match hit {
        Hit::Inside | Hit::Edge(0, 0) => HTCLIENT,
        Hit::Handle => HTCAPTION,
        Hit::Maximize => HTMAXBUTTON,
        Hit::Edge(-1, -1) => HTTOPLEFT,
        Hit::Edge(1, -1) => HTTOPRIGHT,
        Hit::Edge(-1, 1) => HTBOTTOMLEFT,
        Hit::Edge(1, 1) => HTBOTTOMRIGHT,
        Hit::Edge(-1, _) => HTLEFT,
        Hit::Edge(1, _) => HTRIGHT,
        Hit::Edge(_, -1) => HTTOP,
        Hit::Edge(..) => HTBOTTOM,
    }
}

/// Le menu du clic droit : restaurer, déplacer, dimensionner, réduire, agrandir, fermer.
fn window_menu(window: HWND, (x, y): (i32, i32), resizes: bool) {
    // SAFETY: appels ordinaires sur notre fenêtre ; le menu appartient à Windows, qui le garde.
    unsafe {
        let menu = GetSystemMenu(window, false);
        let zoomed = IsZoomed(window).as_bool();
        for (item, on) in [
            (SC_RESTORE, zoomed),
            (SC_MOVE, !zoomed),
            (SC_SIZE, !zoomed),
            (SC_MINIMIZE, true),
            (SC_MAXIMIZE, !zoomed && resizes),
            (SC_CLOSE, true),
        ] {
            let _ = EnableMenuItem(menu, item, MF_BYCOMMAND | if on { MF_ENABLED } else { MF_GRAYED });
        }
        let _ = SetMenuDefaultItem(menu, SC_CLOSE, 0);
        let chosen = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_RIGHTBUTTON, x, y, None, window, None);
        if chosen.0 != 0 {
            let _ = PostMessageW(Some(window), WM_SYSCOMMAND, WPARAM(chosen.0 as usize), LPARAM(0));
        }
    }
}

/// Une barre des tâches qui se cache ne revient que si la fenêtre agrandie lui laisse un pixel.
fn leave_room(window: HWND, params: &mut NCCALCSIZE_PARAMS) {
    let mut bar = APPBARDATA { cbSize: u32::try_from(size_of::<APPBARDATA>()).unwrap_or(0), ..Default::default() };
    // SAFETY: simples lectures ; `bar` est à nous.
    let hides = unsafe { IsZoomed(window).as_bool() && SHAppBarMessage(ABM_GETSTATE, &raw mut bar) & ABS_AUTOHIDE as usize != 0 };
    if hides && resizable(window) {
        params.rgrc[0].bottom -= 1;
    }
}

/// Passe devant la procédure de la fenêtre, et lui laisse tout ce qui ne nous regarde pas.
unsafe extern "system" fn procedure(window: HWND, message: u32, wide: WPARAM, long: LPARAM, _id: usize, data: usize) -> LRESULT {
    let title = data as *mut Title;
    // SAFETY: les arguments sont ceux que Windows vient de donner, ou un message de souris ordinaire.
    let pass = |message, wide, long| unsafe { DefSubclassProc(window, message, wide, long) };
    if message == WM_NCDESTROY {
        // SAFETY: dernier message de la fenêtre : on se retire, puis on libère ce qu'`install` avait confié.
        unsafe {
            let _ = RemoveWindowSubclass(window, Some(procedure), SUBCLASS);
            drop(Box::from_raw(title));
        }
        return pass(message, wide, long);
    }
    // SAFETY: valable jusqu'à WM_NCDESTROY, et jamais emprunté en écriture. La référence n'est
    // plus lue après un `pass`, qui peut fermer la fenêtre.
    let title = unsafe { &*title };
    // L'interface dessine ce bouton comme les autres : elle reçoit les mêmes messages que pour les autres.
    let forward = |message, held| {
        let (x, y) = inside(window, long);
        pass(message, WPARAM(held), LPARAM((x & 0xffff | (y & 0xffff) << 16) as isize))
    };
    let on_maximize = wide.0 == HTMAXBUTTON as usize;
    match message {
        WM_NCHITTEST => return LRESULT(code(title.hit(window, inside(window, long))) as isize),
        WM_NCCALCSIZE if wide.0 != 0 => {
            let result = pass(message, wide, long);
            // SAFETY: Windows garantit ce contenu quand `wide` n'est pas nul.
            leave_room(window, unsafe { &mut *(long.0 as *mut NCCALCSIZE_PARAMS) });
            return result;
        }
        WM_NCMOUSEMOVE if on_maximize => {
            if !title.over.replace(true) {
                let mut leave = TRACKMOUSEEVENT {
                    cbSize: u32::try_from(size_of::<TRACKMOUSEEVENT>()).unwrap_or(0),
                    dwFlags: TME_LEAVE | TME_NONCLIENT,
                    hwndTrack: window,
                    dwHoverTime: 0,
                };
                // SAFETY: `leave` est à nous.
                let _ = unsafe { TrackMouseEvent(&raw mut leave) };
            }
            forward(WM_MOUSEMOVE, 0);
        }
        // winit croit la souris dehors dès qu'elle est sur ce bouton.
        WM_MOUSELEAVE if title.over.get() => return LRESULT(0),
        WM_NCMOUSELEAVE | WM_NCMOUSEMOVE => {
            if title.over.replace(false) {
                pass(WM_MOUSELEAVE, WPARAM(0), LPARAM(0));
            }
        }
        WM_MOUSEMOVE => title.over.set(false),
        WM_NCLBUTTONDOWN | WM_NCLBUTTONDBLCLK if on_maximize => {
            // MK_LBUTTON : le bouton gauche est tenu.
            return forward(WM_LBUTTONDOWN, 1);
        }
        WM_NCLBUTTONUP if on_maximize => return forward(WM_LBUTTONUP, 0),
        // Windows n'ouvre ce menu de lui-même que sur les barres qu'il dessine.
        WM_NCRBUTTONDOWN if wide.0 == HTCAPTION as usize => return LRESULT(0),
        WM_NCRBUTTONUP if wide.0 == HTCAPTION as usize => {
            let resizes = title.zones.borrow().maximize.is_some();
            window_menu(window, point(long), resizes);
            return LRESULT(0);
        }
        // Sans bouton pour agrandir, comme dans le mini-lecteur, le double clic n'agrandit pas non plus.
        WM_NCLBUTTONDBLCLK if wide.0 == HTCAPTION as usize && title.zones.borrow().maximize.is_none() => return LRESULT(0),
        _ => {}
    }
    pass(message, wide, long)
}
