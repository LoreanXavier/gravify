//! The parts that pages, panels and bars are put together from. A page asks for a part and says what it stands for. How
//! it looks, moves and answers to the pointer is decided here once.

mod button;
mod card;
mod episode;
pub(crate) mod eye;
pub(crate) mod menu;
mod page;
pub(crate) use page::{
    backdrop, fall, glow, header_parts, header_rows, metadata_size, shades, solid, tint, title as entity_title,
};
mod feedback;
mod grave;
mod groove;
pub(crate) use grave::{whole as whole_grave, whole_unit, Grave, Mood, AROUND, LINES};
mod heights;
mod links;
pub(crate) use feedback::empty;
pub use feedback::{classic_scrollbar, failed, loading, panel_body, scrollbar, skeleton, CLASSIC_BAR};
pub(crate) use feedback::{eyes, form_notice, grave as grave_in, nothing_yet, row_line, run_out, slow};
pub(crate) use heights::Heights;
mod input;
mod logo;
pub(crate) mod moves;
pub(crate) use logo::{logo, rising};
mod picture;
pub(crate) mod popup;
pub(crate) use button::{button_size, switch, wrapping_button, wrapping_button_in, wrapping_button_size};
pub use popup::{popover, select, Choice, ChoiceKeys, Choices};
pub(crate) use popup::{select_in, settings_value};
mod save;
pub(crate) use save::{check, pressed as sign_pressed, save_button, save_button_in, sign as save_sign, Signs};
mod slider;
pub(crate) use input::field_label;
pub use input::{field, Field};
pub(crate) use slider::Stops;
pub use slider::{Slide, Slider};
pub(crate) mod tooltip;
mod tracks;
pub(crate) mod tracks_mix;

pub use button::{
    action_pill, button, checkbox, chip, explicit, icon_button, icon_chip, link, locked_button, pill, play_button,
    toggle, white_play, Fill, Size,
};
pub(crate) use button::{
    all_link, art_play, bare_sign, button_in, chip_in, chip_styled, focus_play, grown, icon_button_in,
    labeled_checkbox, linked_text, paint_play, paint_sign, pill_response, play_sign, play_sign_at_once, player_sign,
    show_all, signed_link, swatch, underline, Byline,
};
pub use card::{card, card_height, columns, grid, grid_with, shelf, Shelf};
pub(crate) use card::{edge_mask, explicit_badge, home_shelf, led_shelf, row_height, Grids};
pub(crate) use episode::new_episode;
pub use episode::{episode_list, episode_row, has_progress, EpisodeRow};
pub(crate) use episode::{length_line, listened, one_line};
pub(crate) use groove::Groove;
pub(crate) use links::text_links;
pub use menu::{draw_open as draw_menus, Entry, Open};
pub(crate) use moves::{Cues, Pose};
pub use page::{header, header_size, scroll_page, view, Header, TopBar};
pub(crate) use picture::{canvas_still, has_sign, header_picture, picture_closer, picture_plain, playing_sign};
pub use picture::{episodes_cover, equalizer, liked_cover, mosaic, picture, picture_tinted, stacked, Blank, Shape};
pub use tracks::{track_list, track_list_mixed, track_list_with_discs, Column, Song, TrackList};

pub(crate) use tracks::{rows_start, still_loading};

#[cfg(test)]
pub(crate) mod tests;
