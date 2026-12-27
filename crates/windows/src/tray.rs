//! L'icône près de l'horloge : rouvrir la fenêtre, commander la musique et quitter.
//!
//! Une fenêtre cachée ne se redessine plus : tout ce qui la fait revenir passe donc par Windows,
//! sans attendre l'interface.

use std::cell::{Cell, RefCell};

use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Shell::{
    DefSubclassProc, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY, NOTIFYICONDATAW, RemoveWindowSubclass,
    SetWindowSubclass, Shell_NotifyIconW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, DestroyMenu, GetCursorPos, HICON, IDI_APPLICATION, IsIconic, LoadIconW, MF_GRAYED, MF_SEPARATOR,
    MF_STRING, PostMessageW, RegisterWindowMessageW, SW_HIDE, SW_RESTORE, SW_SHOW, SetForegroundWindow, ShowWindow, TPM_RETURNCMD,
    TPM_RIGHTBUTTON, TrackPopupMenu, WM_APP, WM_CLOSE, WM_CONTEXTMENU, WM_LBUTTONUP, WM_NCDESTROY, WM_NULL, WM_RBUTTONUP,
};
use windows::core::{HSTRING, PCWSTR, w};

const SUBCLASS: usize = 0x756e_6974;
/// Nos messages : la souris sur l'icône, puis un état de la lecture qui a peut-être changé.
const MOUSE: u32 = WM_APP + 0x352;
const REFRESH: u32 = WM_APP + 0x353;
/// Numéro donné à l'icône du programme par le compilateur de ressources.
const PROGRAM_ICON: usize = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Press {
    Open,
    Toggle,
    Next,
    Previous,
    Quit,
}

impl Press {
    const ALL: [Self; 5] = [Self::Open, Self::Toggle, Self::Next, Self::Previous, Self::Quit];

    /// Jamais zéro : c'est la réponse d'un menu refermé sans choix.
    fn id(self) -> usize {
        self as usize + 1
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shown {
    /// Bulle au survol : le titre en cours.
    pub tip: String,
    pub ready: bool,
    pub playing: bool,
    /// Augmente quand quelqu'un relance Unisson déjà ouvert.
    pub wanted: u64,
}

/// Poignée de l'icône, utilisable depuis n'importe quel fil.
#[derive(Debug, Clone, Copy)]
pub struct Tray(isize);

impl Tray {
    /// Ajoute l'icône de cette fenêtre, sur le fil qui l'a créée. `look` et `press` y sont appelés aussi.
    pub fn install(
        window: &impl HasWindowHandle,
        look: impl Fn() -> Shown + 'static,
        press: impl Fn(Press) + 'static,
    ) -> windows::core::Result<Self> {
        let failed = || windows::core::Error::from(windows::Win32::Foundation::E_HANDLE);
        let RawWindowHandle::Win32(handle) = window.window_handle().map_err(|_| failed())?.as_raw() else { return Err(failed()) };
        let window = HWND(handle.hwnd.get() as *mut _);
        let first = look();
        let icon = Box::new(Icon {
            // SAFETY: le texte est constant et terminé par un zéro.
            created: unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) },
            wanted: Cell::new(first.wanted),
            shown: RefCell::new(None),
            look: Box::new(look),
            press: Box::new(press),
        });
        let data = Box::into_raw(icon);
        // SAFETY: `data` reste valable jusqu'à WM_NCDESTROY, où `procedure` le reprend.
        if !unsafe { SetWindowSubclass(window, Some(procedure), SUBCLASS, data as usize) }.as_bool() {
            // SAFETY: Windows a refusé `data`, personne d'autre ne le connaît.
            drop(unsafe { Box::from_raw(data) });
            return Err(windows::core::Error::from_thread());
        }
        let tray = Self(handle.hwnd.get());
        tray.refresh();
        Ok(tray)
    }

    /// Fait relire l'état de la lecture.
    pub fn refresh(self) {
        // SAFETY: un message sans pointeur ; vers une fenêtre disparue, il est simplement refusé.
        let _ = unsafe { PostMessageW(Some(self.window()), REFRESH, WPARAM(0), LPARAM(0)) };
    }

    /// Ne laisse que l'icône.
    pub fn hide(self) {
        // SAFETY: appel ordinaire ; sans effet sur une fenêtre disparue.
        let _ = unsafe { ShowWindow(self.window(), SW_HIDE) };
    }

    fn window(self) -> HWND {
        HWND(self.0 as *mut _)
    }
}

struct Icon {
    created: u32,
    wanted: Cell<u64>,
    /// Ce que Windows montre déjà.
    shown: RefCell<Option<Shown>>,
    look: Box<dyn Fn() -> Shown>,
    press: Box<dyn Fn(Press)>,
}

fn describe(window: HWND, tip: &str) -> NOTIFYICONDATAW {
    let mut about = NOTIFYICONDATAW {
        cbSize: size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: window,
        uID: 1,
        uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP,
        uCallbackMessage: MOUSE,
        hIcon: program_icon(),
        ..Default::default()
    };
    // La dernière case reste à zéro : elle termine le texte.
    let last = about.szTip.len() - 1;
    about.szTip[..last].iter_mut().zip(tip.encode_utf16()).for_each(|(to, from)| *to = from);
    about
}

/// Partagée par Windows : elle ne se libère pas.
fn program_icon() -> HICON {
    // SAFETY: un numéro de ressource tient lieu de nom, comme Windows le prévoit.
    unsafe {
        let program = GetModuleHandleW(None).map(|module| HINSTANCE(module.0)).ok();
        LoadIconW(program, PCWSTR(PROGRAM_ICON as *const u16)).or_else(|_| LoadIconW(None, IDI_APPLICATION)).unwrap_or_default()
    }
}

impl Icon {
    fn draw(&self, window: HWND) {
        let now = (self.look)();
        if self.wanted.replace(now.wanted) != now.wanted {
            open(window);
        }
        let Ok(mut shown) = self.shown.try_borrow_mut() else { return };
        if shown.as_ref().is_some_and(|shown| shown.tip == now.tip) {
            return;
        }
        let about = describe(window, &now.tip);
        let order = if shown.is_some() { NIM_MODIFY } else { NIM_ADD };
        // SAFETY: Windows copie `about`, dont la taille est annoncée.
        if unsafe { Shell_NotifyIconW(order, &about) }.as_bool() {
            *shown = Some(now);
        }
    }

    fn menu(&self, window: HWND) {
        let now = (self.look)();
        let greyed = if now.ready { MF_STRING } else { MF_STRING | MF_GRAYED };
        let words = |press| match press {
            Press::Open => ("Ouvrir Unisson", MF_STRING),
            Press::Toggle if now.playing => ("Pause", greyed),
            Press::Toggle => ("Lecture", greyed),
            Press::Next => ("Titre suivant", greyed),
            Press::Previous => ("Titre précédent", greyed),
            Press::Quit => ("Quitter", MF_STRING),
        };
        // SAFETY: appels ordinaires sur un menu que l'on vient de créer et que l'on détruit.
        // Les textes vivent jusqu'à la fin de chaque appel, et Windows les copie.
        let chosen = unsafe {
            let Ok(menu) = CreatePopupMenu() else { return };
            for press in Press::ALL {
                if matches!(press, Press::Toggle | Press::Quit) {
                    let _ = AppendMenuW(menu, MF_SEPARATOR, 0, None);
                }
                let (text, flags) = words(press);
                let _ = AppendMenuW(menu, flags, press.id(), &HSTRING::from(text));
            }
            let mut at = POINT::default();
            let _ = GetCursorPos(&mut at);
            // Sans le premier plan, le menu ne se refermerait pas en cliquant ailleurs.
            let _ = SetForegroundWindow(window);
            let chosen = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_RIGHTBUTTON, at.x, at.y, None, window, None);
            let _ = PostMessageW(Some(window), WM_NULL, WPARAM(0), LPARAM(0));
            let _ = DestroyMenu(menu);
            chosen.0
        };
        let chosen = Press::ALL.into_iter().find(|press| usize::try_from(chosen) == Ok(press.id()));
        if let Some(press) = chosen {
            self.choose(window, press);
        }
    }

    fn choose(&self, window: HWND, press: Press) {
        (self.press)(press);
        match press {
            Press::Open => open(window),
            Press::Quit => {
                // L'interface ne se ferme proprement que si elle se dessine encore.
                open(window);
                // SAFETY: un message sans pointeur.
                let _ = unsafe { PostMessageW(Some(window), WM_CLOSE, WPARAM(0), LPARAM(0)) };
            }
            Press::Toggle | Press::Next | Press::Previous => {}
        }
    }
}

fn open(window: HWND) {
    // SAFETY: appels ordinaires, sur le fil de la fenêtre.
    unsafe {
        let _ = ShowWindow(window, if IsIconic(window).as_bool() { SW_RESTORE } else { SW_SHOW });
        let _ = SetForegroundWindow(window);
    }
}

/// Passe devant la procédure de la fenêtre, et lui laisse tout ce qui ne nous regarde pas.
unsafe extern "system" fn procedure(window: HWND, message: u32, wide: WPARAM, long: LPARAM, _id: usize, data: usize) -> LRESULT {
    let icon = data as *mut Icon;
    if message == WM_NCDESTROY {
        // SAFETY: dernier message de la fenêtre : on se retire, puis on libère ce qu'`install` avait confié.
        unsafe {
            let _ = Shell_NotifyIconW(NIM_DELETE, &describe(window, ""));
            let _ = RemoveWindowSubclass(window, Some(procedure), SUBCLASS);
            drop(Box::from_raw(icon));
            return DefSubclassProc(window, message, wide, long);
        }
    }
    {
        // SAFETY: valable jusqu'à WM_NCDESTROY, et jamais emprunté en écriture.
        let icon = unsafe { &*icon };
        match message {
            REFRESH => {
                icon.draw(window);
                return LRESULT(0);
            }
            MOUSE => {
                match u32::try_from(long.0 & 0xffff).unwrap_or(0) {
                    WM_LBUTTONUP => icon.choose(window, Press::Open),
                    WM_RBUTTONUP | WM_CONTEXTMENU => icon.menu(window),
                    _ => {}
                }
                return LRESULT(0);
            }
            // L'Explorateur a redémarré : l'icône est à remettre.
            _ if message == icon.created => {
                if let Ok(mut shown) = icon.shown.try_borrow_mut() {
                    *shown = None;
                }
                icon.draw(window);
            }
            _ => {}
        }
    }
    // SAFETY: les arguments sont ceux que Windows vient de donner.
    unsafe { DefSubclassProc(window, message, wide, long) }
}
