//! À lancer sous Windows, ou sous Wine.
#![cfg(windows)]

use std::num::NonZeroIsize;
use std::sync::mpsc;

use raw_window_handle::{HandleError, HasWindowHandle, RawWindowHandle, Win32WindowHandle, WindowHandle};
use unisson_windows::taskbar::{Buttons, Press, Shown};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::Shell::THBN_CLICKED;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, DispatchMessageW, MSG, PM_REMOVE, PeekMessageW, SendMessageW, WINDOW_EX_STYLE, WM_COMMAND,
    WS_OVERLAPPED,
};
use windows::core::w;

struct Window(HWND);

impl HasWindowHandle for Window {
    fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
        let handle = NonZeroIsize::new(self.0.0 as isize).ok_or(HandleError::Unavailable)?;
        // SAFETY: la fenêtre vit jusqu'à la fin du test.
        Ok(unsafe { WindowHandle::borrow_raw(RawWindowHandle::Win32(Win32WindowHandle::new(handle))) })
    }
}

#[test]
fn les_clics_arrivent_et_l_etat_est_relu() {
    // SAFETY: une fenêtre ordinaire d'une classe fournie par Windows.
    let window =
        unsafe { CreateWindowExW(WINDOW_EX_STYLE(0), w!("STATIC"), w!("essai"), WS_OVERLAPPED, 0, 0, 10, 10, None, None, None, None) };
    let window = Window(window.expect("fenêtre"));
    let (pressed, presses) = mpsc::channel();
    let (looked, looks) = mpsc::channel();
    let look = move || {
        let _ = looked.send(());
        Shown { ready: true, playing: true }
    };
    let buttons = Buttons::install(&window, look, move |press| pressed.send(press).expect("test en cours")).expect("boutons");
    for id in 0..4 {
        // SAFETY: le message que Windows enverrait.
        unsafe { SendMessageW(window.0, WM_COMMAND, Some(WPARAM((THBN_CLICKED as usize) << 16 | id)), Some(LPARAM(0))) };
    }
    assert_eq!(presses.try_iter().collect::<Vec<_>>(), [Press::Previous, Press::Toggle, Press::Next]);

    std::thread::spawn(move || buttons.refresh()).join().expect("fil");
    let mut message = MSG::default();
    // SAFETY: la boucle de messages habituelle, puis la fin de la fenêtre.
    unsafe {
        while PeekMessageW(&raw mut message, None, 0, 0, PM_REMOVE).as_bool() {
            DispatchMessageW(&raw const message);
        }
        DestroyWindow(window.0).expect("fermeture");
    }
    // Une fois à l'installation, une fois à la demande.
    assert_eq!(looks.try_iter().count(), 2);
    assert!(presses.recv().is_err(), "tout est libéré avec la fenêtre");
}
