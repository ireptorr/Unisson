//! Les amis suivis dans l'application de Spotify, avec leur dernière écoute.

use eframe::egui::{CursorIcon, Id, OpenUrl, Popup, Rect, Role, Sense, Ui, WidgetInfo, pos2, vec2};
use unisson_core::{Command, SpotifyFriend, SpotifyFriends, SpotifyJamAsk as Ask, SpotifyJamStep as Step};
use unisson_protocol::Profile;

use crate::cx::Cx;
use crate::format::ago;
use crate::icons;
use crate::pages::Route;
use crate::people::{PAD, section};
use crate::theme::{PANEL, QUICK, RAISED, SOFT, TEXT, body, mix, strong};
use crate::widgets::{self, Tone, button, menu, menu_item, paint_line};

const ROW: f32 = 60.0;

/// Vrai quand aucun ami Spotify n'est montré.
pub fn list(ui: &mut Ui, cx: &mut Cx) -> bool {
    let jam = cx.state.spotify_jam.clone();
    let note = |ui: &mut Ui, text: &str| {
        let (_, rect) = ui.allocate_space(vec2(ui.available_width(), 28.0));
        paint_line(ui, pos2(rect.left() + PAD + 4.0, rect.center().y), text, body(13.0), SOFT, rect.width() - 2.0 * PAD);
    };
    let ask = |ui: &mut Ui, text: &str| {
        ui.add_space(6.0);
        let clicked = ui.vertical_centered(|ui| button(ui, text, Tone::Quiet).clicked()).inner;
        ui.add_space(10.0);
        clicked
    };
    match (jam.step, &jam.friends) {
        // L'avertissement est dans les réglages : on n'active rien d'ici.
        (Step::Off, _) => {
            if ask(ui, "Activer mes amis Spotify") {
                cx.go(Route::Settings);
            }
        }
        (Step::LoggedOut, _) => {
            if ask(ui, "Se connecter pour voir mes amis") {
                cx.send(Command::SpotifyJam(Ask::Login));
            }
        }
        (_, SpotifyFriends::Loading) => {
            section(ui, "Sur Spotify");
            note(ui, "Chargement…");
        }
        (_, SpotifyFriends::Failed) => {
            section(ui, "Sur Spotify");
            note(ui, "Spotify n'a pas donné la liste.");
        }
        (_, SpotifyFriends::Known(friends)) if friends.is_empty() => {
            section(ui, "Sur Spotify");
            note(ui, "Personne ne partage son écoute.");
        }
        (_, SpotifyFriends::Known(friends)) => {
            section(ui, "Sur Spotify");
            let id = ui.scope_id().with("ami-spotify");
            widgets::visible_rows(ui, friends.len(), ROW, |ui, index, rect| {
                row(ui, cx, rect, id.with(&friends[index].id), &friends[index]);
            });
            ui.add_space(8.0);
            return false;
        }
    }
    true
}

fn row(ui: &mut Ui, cx: &mut Cx, rect: Rect, id: Id, friend: &SpotifyFriend) {
    let frame = rect.shrink2(vec2(8.0, 2.0));
    let area = ui.interact(frame, id, Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
    area.widget_info(|| WidgetInfo::labeled(Role::Button, true, format!("Lire ce qu'écoute {}", friend.name)));
    let hover = ui.ctx().animate_bool_with_time(id.with("survol"), area.hovered(), QUICK);
    if hover > 0.0 {
        ui.painter().rect_filled(frame, 12, mix(PANEL, RAISED, hover * 0.8));
    }
    widgets::focus_ring(ui, &area, frame, 12);

    let middle = rect.center().y;
    let person = Profile { id: friend.id.clone(), name: friend.name.clone(), image: friend.image.clone() };
    widgets::avatar(ui, cx, pos2(rect.left() + PAD + 22.0, middle), 40.0, &person, false, PANEL);
    let left = rect.left() + PAD + 54.0;
    let width = rect.right() - PAD - left;
    let when = if friend.at == 0 { String::new() } else { ago(friend.at, cx.state.social.server_now()) };
    let name = paint_line(ui, pos2(left, middle - 10.0), &friend.name, strong(14.5), TEXT, width - 84.0);
    paint_line(ui, pos2(left + name + 8.0, middle - 9.5), &when, body(12.5), SOFT, width - name - 8.0);
    let words = if friend.artist.is_empty() { friend.track.clone() } else { format!("{} · {}", friend.track, friend.artist) };
    paint_line(ui, pos2(left, middle + 11.0), &words, body(13.0), SOFT, width);

    if area.clicked() {
        cx.send(Command::PlayUri(friend.track_uri.clone()));
    }
    menu(Popup::context_menu(&area), |ui| {
        if menu_item(ui, icons::PLAY_FILLED, "Lire ce titre", false) {
            cx.send(Command::PlayUri(friend.track_uri.clone()));
        }
        if menu_item(ui, icons::USER_ROUND, "Voir son profil Spotify", false) {
            ui.ctx().open_url(OpenUrl::new_tab(format!("https://open.spotify.com/user/{}", friend.id)));
        }
    });
}
