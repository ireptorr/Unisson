//! Titre précédent, pause et titre suivant, sous l'aperçu de la fenêtre dans la barre des tâches.
//!
//! Windows envoie les clics à la fenêtre : on s'intercale devant sa procédure. Les boutons
//! marchent donc fenêtre réduite, sans attendre que l'interface se redessine.

use std::cell::RefCell;

use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::Win32::UI::HiDpi::{GetDpiForWindow, GetSystemMetricsForDpi};
use windows::Win32::UI::Shell::{
    DefSubclassProc, ITaskbarList3, RemoveWindowSubclass, SetWindowSubclass, THB_FLAGS, THB_ICON, THB_TOOLTIP, THBF_DISABLED, THBF_ENABLED,
    THBN_CLICKED, THUMBBUTTON, TaskbarList,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateIcon, DestroyIcon, HICON, PostMessageW, RegisterWindowMessageW, SM_CXSMICON, WM_APP, WM_COMMAND, WM_DPICHANGED, WM_NCDESTROY,
    WM_SETTINGCHANGE,
};
use windows::core::w;
use windows_registry::CURRENT_USER;

use crate::glyph::Glyph;

const THEME: &str = r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize";
const SUBCLASS: usize = 0x756e_6973;
/// Notre message : l'état de la lecture a peut-être changé.
const REFRESH: u32 = WM_APP + 0x351;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Press {
    Previous,
    Toggle,
    Next,
}

impl Press {
    const ALL: [Self; 3] = [Self::Previous, Self::Toggle, Self::Next];

    /// Numéro du bouton pour Windows.
    fn id(self) -> u16 {
        self as u16
    }

    fn face(self, playing: bool) -> (Glyph, &'static str) {
        match self {
            Self::Previous => (Glyph::Previous, "Titre précédent"),
            Self::Toggle if playing => (Glyph::Pause, "Pause"),
            Self::Toggle => (Glyph::Play, "Lecture"),
            Self::Next => (Glyph::Next, "Titre suivant"),
        }
    }
}

/// Ce que les boutons montrent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Shown {
    /// Faux tant que rien n'est lancé : les boutons sont grisés.
    pub ready: bool,
    pub playing: bool,
}

/// Poignée pour prévenir les boutons, depuis n'importe quel fil.
#[derive(Debug, Clone, Copy)]
pub struct Buttons(isize);

impl Buttons {
    /// Ajoute les boutons à cette fenêtre, sur le fil qui l'a créée. `look` et `press` y sont appelés aussi.
    pub fn install(
        window: &impl HasWindowHandle,
        look: impl Fn() -> Shown + 'static,
        press: impl Fn(Press) + 'static,
    ) -> windows::core::Result<Self> {
        let failed = || windows::core::Error::from(windows::Win32::Foundation::E_HANDLE);
        let RawWindowHandle::Win32(handle) = window.window_handle().map_err(|_| failed())?.as_raw() else { return Err(failed()) };
        let window = HWND(handle.hwnd.get() as *mut _);
        let toolbar = Box::new(Toolbar {
            // SAFETY: le texte est constant et terminé par un zéro.
            created: unsafe { RegisterWindowMessageW(w!("TaskbarButtonCreated")) },
            look: Box::new(look),
            press: Box::new(press),
            drawn: RefCell::default(),
        });
        let data = Box::into_raw(toolbar);
        // SAFETY: `data` reste valable jusqu'à WM_NCDESTROY, où `procedure` le reprend.
        if !unsafe { SetWindowSubclass(window, Some(procedure), SUBCLASS, data as usize) }.as_bool() {
            // SAFETY: Windows a refusé `data`, personne d'autre ne le connaît.
            drop(unsafe { Box::from_raw(data) });
            return Err(windows::core::Error::from_thread());
        }
        let buttons = Self(handle.hwnd.get());
        buttons.refresh();
        Ok(buttons)
    }

    /// Fait relire l'état de la lecture.
    pub fn refresh(self) {
        ask_refresh(HWND(self.0 as *mut _));
    }
}

fn ask_refresh(window: HWND) {
    // SAFETY: un message sans pointeur ; vers une fenêtre disparue, il est simplement refusé.
    let _ = unsafe { PostMessageW(Some(window), REFRESH, WPARAM(0), LPARAM(0)) };
}

struct Toolbar {
    created: u32,
    look: Box<dyn Fn() -> Shown>,
    press: Box<dyn Fn(Press)>,
    drawn: RefCell<Option<Drawn>>,
}

/// Ce que la barre des tâches affiche déjà.
struct Drawn {
    list: ITaskbarList3,
    shown: Shown,
    _icons: [Icon; 3],
}

impl Toolbar {
    /// `again` : même si l'état n'a pas bougé, parce que les couleurs, la taille ou la barre ont changé.
    fn draw(&self, window: HWND, again: bool) {
        // Windows peut nous rappeler pendant que l'on parle à la barre des tâches : ce sera pour après.
        let Ok(mut drawn) = self.drawn.try_borrow_mut() else { return ask_refresh(window) };
        let shown = (self.look)();
        if !again && drawn.as_ref().is_some_and(|drawn| drawn.shown == shown) {
            return;
        }
        // Refusé tant que la barre des tâches n'a pas créé notre bouton : elle préviendra.
        if let Ok(now) = show(window, shown, drawn.as_ref().map(|drawn| &drawn.list)) {
            *drawn = Some(now);
        }
    }

    fn forget(&self) {
        if let Ok(mut drawn) = self.drawn.try_borrow_mut() {
            *drawn = None;
        }
    }
}

/// Ajoute les boutons, ou met à jour ceux que `list` a déjà ajoutés.
fn show(window: HWND, shown: Shown, list: Option<&ITaskbarList3>) -> windows::core::Result<Drawn> {
    let icons = [icon(window, Press::Previous, shown)?, icon(window, Press::Toggle, shown)?, icon(window, Press::Next, shown)?];
    let buttons = Press::ALL.map(|press| {
        let mut button = THUMBBUTTON {
            dwMask: THB_ICON | THB_TOOLTIP | THB_FLAGS,
            iId: press.id().into(),
            hIcon: icons[usize::from(press.id())].0,
            dwFlags: if shown.ready { THBF_ENABLED } else { THBF_DISABLED },
            ..Default::default()
        };
        // La dernière case reste à zéro : elle termine le texte.
        let last = button.szTip.len() - 1;
        button.szTip[..last].iter_mut().zip(press.face(shown.playing).1.encode_utf16()).for_each(|(to, from)| *to = from);
        button
    });
    // SAFETY: appels COM ordinaires, sur le fil de la fenêtre où winit a initialisé COM.
    // Windows copie les boutons ; les icônes vivent dans `Drawn`.
    unsafe {
        let list = match list {
            Some(list) => {
                list.ThumbBarUpdateButtons(window, &buttons)?;
                list.clone()
            }
            None => {
                let list: ITaskbarList3 = CoCreateInstance(&TaskbarList, None, CLSCTX_INPROC_SERVER)?;
                list.HrInit()?;
                list.ThumbBarAddButtons(window, &buttons)?;
                list
            }
        };
        Ok(Drawn { list, shown, _icons: icons })
    }
}

struct Icon(HICON);

impl Drop for Icon {
    fn drop(&mut self) {
        // SAFETY: cette icône est à nous et n'est plus affichée.
        let _ = unsafe { DestroyIcon(self.0) };
    }
}

fn icon(window: HWND, press: Press, shown: Shown) -> windows::core::Result<Icon> {
    // SAFETY: simples lectures ; zéro si la fenêtre n'existe plus.
    let side = unsafe { GetSystemMetricsForDpi(SM_CXSMICON, GetDpiForWindow(window).max(96)) }.max(16);
    // L'aperçu suit le thème de la barre des tâches, pas celui des applications.
    let light = CURRENT_USER.open(THEME).and_then(|key| key.get_u32("SystemUsesLightTheme")).is_ok_and(|light| light == 1);
    let shade = if light { 0x20 } else { 0xff };
    let pixels: Vec<u8> =
        press.face(shown.playing).0.draw(side.unsigned_abs() as usize).into_iter().flat_map(|alpha| [shade, shade, shade, alpha]).collect();
    // Un bit par pixel, lignes de seize bits. Ignoré dès que l'image porte sa propre transparence.
    let mask = vec![0u8; pixels.len()];
    // SAFETY: les deux images couvrent `side` × `side` pixels, et Windows les copie.
    unsafe { CreateIcon(None, side, side, 1, 32, mask.as_ptr(), pixels.as_ptr()) }.map(Icon)
}

/// Passe devant la procédure de la fenêtre, et lui laisse tout ce qui ne nous regarde pas.
unsafe extern "system" fn procedure(window: HWND, message: u32, wide: WPARAM, long: LPARAM, _id: usize, data: usize) -> LRESULT {
    let toolbar = data as *mut Toolbar;
    if message == WM_NCDESTROY {
        // SAFETY: dernier message de la fenêtre : on se retire, puis on libère ce qu'`install` avait confié.
        unsafe {
            let _ = RemoveWindowSubclass(window, Some(procedure), SUBCLASS);
            drop(Box::from_raw(toolbar));
            return DefSubclassProc(window, message, wide, long);
        }
    }
    {
        // SAFETY: valable jusqu'à WM_NCDESTROY, et jamais emprunté en écriture.
        let toolbar = unsafe { &*toolbar };
        let (low, high) = (wide.0 & 0xffff, wide.0 >> 16 & 0xffff);
        match message {
            REFRESH => {
                toolbar.draw(window, false);
                return LRESULT(0);
            }
            WM_COMMAND if high == THBN_CLICKED as usize => {
                if let Some(press) = Press::ALL.into_iter().find(|press| usize::from(press.id()) == low) {
                    (toolbar.press)(press);
                    return LRESULT(0);
                }
            }
            WM_SETTINGCHANGE | WM_DPICHANGED => toolbar.draw(window, true),
            // Aussi après un redémarrage de l'Explorateur : tout est à refaire.
            _ if message == toolbar.created => {
                toolbar.forget();
                toolbar.draw(window, true);
            }
            _ => {}
        }
    }
    // SAFETY: les arguments sont ceux que Windows vient de donner.
    unsafe { DefSubclassProc(window, message, wide, long) }
}
