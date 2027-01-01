//! Monochrome paths for the desktop controls. Pass an Icon directly to Painter::icon.
//! Where the small artwork differs, select it before applying the window's scale.

use rust_glass::icon::{IconPaths, IconSource, Part, Part::*};

macro_rules! icons {
    ($($name:ident: [$($small:expr),+] $(/ [$($large:expr),+])?;)*) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        pub enum Icon { $($name),* }

        impl Icon {
            pub const ALL: &'static [Self] = &[$(Self::$name),*];

            pub fn name(self) -> &'static str {
                match self { $(Self::$name => stringify!($name)),* }
            }
        }

        impl IconSource for Icon {
            fn paths(self, size: f32) -> &'static IconPaths {
                match self {
                    $(Self::$name => {
                        $(if size >= 20.0 {
                            return &IconPaths { name: stringify!($name), grid: 24, parts: &[$($large),+] };
                        })?
                        &IconPaths { name: stringify!($name), grid: 16, parts: &[$($small),+] }
                    }),*
                }
            }
        }
    };
}

const RING: Part = Stroke(1.5, "M8 .75A7.25 7.25 0 1 1 8 15.25A7.25 7.25 0 1 1 8 .75Z");
const LARGE_RING: Part = Stroke(2., "M12 2A10 10 0 1 1 12 22A10 10 0 1 1 12 2Z");
const DISK: Part = Fill("M8 0A8 8 0 1 1 8 16A8 8 0 1 1 8 0Z");
const LARGE_DISK: Part = Fill("M12 1A11 11 0 1 1 12 23A11 11 0 1 1 12 1Z");
const TICK: &str = "M3.2 8.5L4.3 7.4L6.5 9.6L11.6 4.5L12.7 5.6L6.5 11.8Z";
const SPEAKER: Part = Flat(1.5, "M9.25 1.5L2 6Q-.6 8 2 10L9.25 14.5Z");
const LOW_WAVE: Part = Flat(1.5, "M11.8 5.8Q13 8 11.8 10.2");
const FIFTEEN: Part = Flat(1.75, "M4.5 13L7.5 11.5V20M14.75 11.75H10.5V15.25H13A2 2 0 0 1 13 19.25H10");
const REPEAT: Part = Flat(
    1.5,
    "M5 13H4Q.75 13 .75 9.75V5Q.75 1.75 4 1.75H12Q15.25 1.75 15.25 5V9.75Q15.25 13 12 13H8M10.6 10.3L7.9 13L10.6 15.7",
);
const LARGE_REPEAT: Part = Flat(2., "M8 19H6Q2 19 2 15V8Q2 4 6 4H18Q22 4 22 8V15Q22 19 18 19H11M15 15L11 19L15 23");
const SHUFFLE_UP: Part = Stroke(1.5, "M.75 13C4.75 13 7.5 4 11.5 4H14.75M12.75 1.5L15 4L12.75 6.5");
const SHUFFLE_DOWN: Part = Stroke(1.5, "M8.5 10.2Q10 12 11.5 12H14.75M12.75 9.5L15 12L12.75 14.5");
const LARGE_SHUFFLE_UP: Part = Stroke(2., "M2 19C9.5 19 11.5 6 18 6H22M19 3L22 6L19 9");
const LARGE_SHUFFLE_DOWN: Part = Stroke(2., "M13.7 15.35Q15.8 18 18.5 18H22M19 15L22 18L19 21");
const HEART: &str = "M8 14.5L2.2 8.7C-2.4 4.1 3.8-1.5 8 2.9C12.2-1.5 18.4 4.1 13.8 8.7Z";
const HOME: &str = "M3 21V8Q3 7.2 4 6.7L11 2.7Q12 2 13 2.7L20 6.7Q21 7.2 21 8V21H14.25V14H9.75V21Z";
const BELL: &str = "M.85 12.75L3.25 8.25V5.75C3.25 3 5.2 .75 8 .75S12.75 3 12.75 5.75V8.25L15.15 12.75Z";
/// The heart on the cover of Liked Songs is wider and rounder than the one of the buttons.
const COVER_HEART: Part = Fill(
    "M7.44 2.98A3.49 3.49 0 0 0 2.42 7.86L6.84 13.16Q8 14.2 9.16 13.16L13.58 7.86A3.49 3.49 0 0 0 8.56 2.98Q8 3.6 7.44 2.98Z",
);
const CLAPPER: Part = Stroke(1.5, "M6.25 13.5A1.75 1.75 0 0 0 9.75 13.5");
const PERSON: &str = "M8 1C4 1 3.9 5.8 6 8V9C6 11 1 10 1 15H15C15 10 10 11 10 9V8C12.1 5.8 12 1 8 1Z";
const HANDHELD: &str = "M11.75 .75A3.5 3.5 0 1 1 11.75 7.75A3.5 3.5 0 1 1 11.75 .75ZM8.25 3.75L1.4 11.4C-.55 13.5 2.5 16.55 4.6 14.6L12.25 7.75";
/// A person with a note beside the shoulder.
const SINGER: &str = "M9 15.25H.75C.75 11.4 5 11.6 5 9.2V8.2C4 7.2 3.75 6.2 3.75 4.7C3.75 2.3 5.4 .75 7.5 .75S11.25 2.3 11.25 4.7C11.25 6.2 10.9 7.3 10 8.2V9.4";
const NOTE: Part = Stroke(1.5, "M15.25 7V13.35A1.9 1.9 0 1 1 11.45 13.35A1.9 1.9 0 1 1 15.25 13.35");
const FRAME: &str = "M1.75 .75H14.25V15.25H1.75Z";
const FOLDER: &str = "M.75 2.75Q.75 2 1.5 2H6L8 4H14.5Q15.25 4 15.25 4.75V13.25Q15.25 14 14.5 14H1.5Q.75 14 .75 13.25Z";
const GLASS: Part = Stroke(1.5, "M7 1A6 6 0 1 1 7 13A6 6 0 1 1 7 1ZM11.25 11.25L15 15");
const GRIP: Part = Flat(1.5, "M1 2.25H3M1 8H3M1 13.75H3");
const BARS: Part = Flat(1.5, "M5 2.25H15M5 8H15M5 13.75H15");

icons! {
    Play: [Fill("M3 1.8Q3 .55 4.15 1.2L15.1 7.3Q16.3 8 15.1 8.7L4.15 14.8Q3 15.45 3 14.2Z")]
        / [Fill("M6 3.9Q6 2.5 7.2 3.2L20.5 11.15Q21.9 12 20.5 12.85L7.2 20.8Q6 21.5 6 20.1Z")];
    Pause: [Fill("M2 1.6Q2 1 2.6 1H5.4Q6 1 6 1.6V14.4Q6 15 5.4 15H2.6Q2 15 2 14.4ZM10 1.6Q10 1 10.6 1H13.4Q14 1 14 1.6V14.4Q14 15 13.4 15H10.6Q10 15 10 14.4Z")]
        / [Stroke(2., "M5 4H8V20H5ZM16 4H19V20H16Z"), Fill("M5 4H8V20H5ZM16 4H19V20H16Z")];
    RowPlay: [Fill("M4 3.1Q4 2.2 4.8 2.65L13.5 7.6Q14.2 8 13.5 8.4L4.8 13.35Q4 13.8 4 12.9Z")];
    RowPause: [Fill("M3.35 2H6V14H3.35ZM10 2H12.65V14H10Z")];
    Next: [Fill("M1 1.75Q1 .5 2.2 1.25L12 6.85V2Q12 1 13 1H14Q15 1 15 2V14Q15 15 14 15H13Q12 15 12 14V9.15L2.2 14.75Q1 15.5 1 14.25Z")]
        / [Stroke(2., "M4 4L18 12L4 20ZM19 4H21V20H19Z"), Fill("M4 4L18 12L4 20Z")];
    Previous: [Fill("M15 1.75Q15 .5 13.8 1.25L4 6.85V2Q4 1 3 1H2Q1 1 1 2V14Q1 15 2 15H3Q4 15 4 14V9.15L13.8 14.75Q15 15.5 15 14.25Z")]
        / [Stroke(2., "M20 4L6 12L20 20ZM5 4H3V20H5Z"), Fill("M20 4L6 12L20 20Z")];
    Shuffle: [SHUFFLE_UP, SHUFFLE_DOWN, Stroke(1.5, "M.75 3Q2.5 3 4.5 5.75")]
        / [LARGE_SHUFFLE_UP, LARGE_SHUFFLE_DOWN, Stroke(2., "M2 5Q5.5 5 8.7 9.1")];
    Suggestion: [Fill("M7 1Q8 7 14 8Q8 9 7 15Q6 9 0 8Q6 7 7 1ZM13 0Q13.5 2.5 16 3Q13.5 3.5 13 6Q12.5 3.5 10 3Q12.5 2.5 13 0Z")]
        / [Fill("M10 2Q12 10 20 12Q12 14 10 22Q8 14 0 12Q8 10 10 2ZM20 0Q20.5 3.5 24 4Q20.5 4.5 20 8Q19.5 4.5 16 4Q19.5 3.5 20 0Z")];
    SmartShuffle: [SHUFFLE_UP, SHUFFLE_DOWN, Fill("M3 .25Q3.4 3 6 3.5Q3.4 4 3 6.75Q2.6 4 0 3.5Q2.6 3 3 .25Z")]
        / [LARGE_SHUFFLE_UP, LARGE_SHUFFLE_DOWN, Fill("M5 0Q5.6 4.4 10 5Q5.6 5.6 5 10Q4.4 5.6 0 5Q4.4 4.4 5 0Z")];
    Die: [Stroke(1.5, "M3.5 1.25H12.5Q14.75 1.25 14.75 3.5V12.5Q14.75 14.75 12.5 14.75H3.5Q1.25 14.75 1.25 12.5V3.5Q1.25 1.25 3.5 1.25Z"), Fill("M5 3.7A1.3 1.3 0 1 1 5 6.3A1.3 1.3 0 1 1 5 3.7ZM11 9.7A1.3 1.3 0 1 1 11 12.3A1.3 1.3 0 1 1 11 9.7ZM8 6.7A1.3 1.3 0 1 1 8 9.3A1.3 1.3 0 1 1 8 6.7Z")];
    Keyboard: [Stroke(1.5, "M2.5 3.25H13.5Q15.25 3.25 15.25 5V11Q15.25 12.75 13.5 12.75H2.5Q.75 12.75 .75 11V5Q.75 3.25 2.5 3.25Z"), Flat(1.5, "M5 10.25H11"), Fill("M4 5.6A.9 .9 0 1 1 4 7.4A.9 .9 0 1 1 4 5.6ZM8 5.6A.9 .9 0 1 1 8 7.4A.9 .9 0 1 1 8 5.6ZM12 5.6A.9 .9 0 1 1 12 7.4A.9 .9 0 1 1 12 5.6Z")];
    Locate: [Stroke(1.5, "M8 2.75A5.25 5.25 0 1 1 8 13.25A5.25 5.25 0 1 1 8 2.75Z"), Flat(1.5, "M8 .25V2.75M8 13.25V15.75M.25 8H2.75M13.25 8H15.75"), Fill("M8 6A2 2 0 1 1 8 10A2 2 0 1 1 8 6Z")];
    LoopPart: [Flat(1.5, "M1.25 2V14M14.75 2V14M4 8H12M9 5L12 8L9 11")];
    Repeat: [REPEAT] / [LARGE_REPEAT];
    RepeatOne: [REPEAT, Flat(1.5, "M6 6.3L8.5 5V10")] / [LARGE_REPEAT, Flat(2., "M9.5 9.5L13 8V15")];
    PlusCircle: [RING, Flat(1.5, "M4 8H12M8 4V12")] / [LARGE_RING, Flat(2., "M6.5 12H17.5M12 6.5V17.5")];
    MinusCircle: [RING, Flat(1.5, "M4 8H12")] / [LARGE_RING, Flat(2., "M6.5 12H17.5")];
    CheckCircle: [DISK, Cut(TICK)] / [LARGE_DISK, Cut("M5.5 12.3L7 10.8L10.25 14.05L17 7.3L18.5 8.8L10.25 17Z")];
    More: [Fill("M1.5 6.5A1.5 1.5 0 1 1 1.5 9.5A1.5 1.5 0 1 1 1.5 6.5ZM8 6.5A1.5 1.5 0 1 1 8 9.5A1.5 1.5 0 1 1 8 6.5ZM14.5 6.5A1.5 1.5 0 1 1 14.5 9.5A1.5 1.5 0 1 1 14.5 6.5Z")] / [Fill("M4.5 10.5A1.5 1.5 0 1 1 4.5 13.5A1.5 1.5 0 1 1 4.5 10.5ZM12 10.5A1.5 1.5 0 1 1 12 13.5A1.5 1.5 0 1 1 12 10.5ZM19.5 10.5A1.5 1.5 0 1 1 19.5 13.5A1.5 1.5 0 1 1 19.5 10.5Z")];
    ThumbUp: [Stroke(1.4, "M1 7H4V15H1ZM4 7L8 1Q10 1 10 4L9 6H14Q15 6 15 8L13.5 14Q13 15 12 15H4Z")];
    ThumbDown: [Stroke(1.4, "M1 9H4V1H1ZM4 9L8 15Q10 15 10 12L9 10H14Q15 10 15 8L13.5 2Q13 1 12 1H4Z")];
    Heart: [Stroke(1.5, HEART)];
    HeartFilled: [Fill(HEART), Stroke(1.5, HEART)];
    CoverBookmark: [Fill("M4.67 1.33H11.33A2 2 0 0 1 13.33 3.33V14A.67 .67 0 0 1 12.35 14.59L8 12.3L3.65 14.59A.67 .67 0 0 1 2.67 14V3.33A2 2 0 0 1 4.67 1.33Z")];
    CoverHeart: [COVER_HEART];
    Queue: [Stroke(1.5, "M3.5 1.75H12.5A1.75 1.75 0 0 1 12.5 5.25H3.5A1.75 1.75 0 0 1 3.5 1.75Z"), Flat(1.5, "M1 9.75H15M1 14.25H15")];
    Devices: [Stroke(1.5, "M6.75 1.75H15.25V14.25H6.75Z"), Flat(1.5, "M4 1.75H.75V10.25H4M2 14.25H4M10 5H12"), Fill("M11 8A2 2 0 1 1 11 12A2 2 0 1 1 11 8Z")]
        / [Stroke(2., "M7 3H1V16H7M11 4Q11 3 12 3H22Q23 3 23 4V20Q23 21 22 21H12Q11 21 11 20ZM17 11.6A2.8 2.8 0 1 1 17 17.2A2.8 2.8 0 1 1 17 11.6Z"), Flat(2., "M4 21H7M16 7.3H18")];
    Sync: [Stroke(1.7, "M1.3 6V10M4.65 3.6V12.4M8 1V15M11.35 3.6V12.4M14.7 6V10")];
    Lyrics: [Stroke(1.5, HANDHELD)];
    LyricsFilled: [Stroke(1.5, HANDHELD), Fill(HANDHELD), Cut("M5.65 1.85L6.35 1.15L12.85 7.65L12.15 8.35Z")];
    Canvas: [Stroke(1.5, FRAME), Fill("M6 5L11 8L6 11Z")];
    CanvasFilled: [Stroke(1.5, FRAME), Fill(FRAME), Cut("M6 5L11 8L6 11Z")];
    NowPlaying: [Stroke(1.5, "M.75 1.75H15.25V14.25H.75Z"), Fill("M6 4.5L11.75 8L6 11.5Z")];
    MiniPlayer: [Flat(1.5, "M7 14.25H.75V1.75H15.25V7"), Fill("M8 9H16V15H8Z")];
    FullScreen: [Stroke(1.5, "M1 5V2H4.5M11.5 2H15V5M15 11V14H11.5M4.5 14H1V11")];
    ExitFullScreen: [Stroke(1.5, "M4.5 2V5H1M15 5H11.5V2M11.5 14V11H15M1 11H4.5V14")];
    VolumeOff: [Flat(1.5, "M9.25 4V1.5L2 6Q-.6 8 2 10L9.25 14.5V12M8.75 5.75L13.25 10.25M13.25 5.75L8.75 10.25")];
    VolumeLow: [SPEAKER, LOW_WAVE];
    VolumeMedium: [SPEAKER, Flat(1.5, "M11.8 4.3Q16.2 8 11.8 11.7")];
    VolumeHigh: [SPEAKER, LOW_WAVE, Flat(1.5, "M11.8 2.75Q18.7 8 11.8 13.25")];
    Back15: [Flat(1.5, "M2 2V6H6M2 6A7 7 0 1 1 12 14M1.5 9L3.5 8V15M9 8H6V11H8A1.5 1.5 0 0 1 8 14H6")]
        / [Flat(2., "M3 4V8H7M3 8A9.5 9.5 0 1 1 17.5 20"), FIFTEEN];
    Forward15: [Flat(1.5, "M14 2V6H10M14 6A7 7 0 1 0 4 14M6.5 9L8.5 8V15M14 8H11V11H13A1.5 1.5 0 0 1 13 14H11")]
        / [Flat(2., "M21 4V8H17M21 8A9.5 9.5 0 1 0 6.5 20"), Flat(1.75, "M8.5 13L11.5 11.5V20M18.75 11.75H14.5V15.25H17A2 2 0 0 1 17 19.25H14")];

    Bars: [Flat(2.5, "M3 5.5V16M8 1.5V16M13 9.5V16")];
    DiscoverCompass: [RING, Fill("M11.9 4.1L9.4 9.4L4.1 11.9L6.6 6.6Z")]
        / [LARGE_RING, Fill("M18 6L14 14L6 18L10 10Z")];
    Search: [GLASS] / [Stroke(2., "M10.5 2A8.5 8.5 0 1 1 10.5 19A8.5 8.5 0 1 1 10.5 2ZM16.5 16.5L21.6 21.6")];
    Home: [Stroke(1.5, "M.75 15V5L8 .75L15.25 5V15H10V10H6V15Z")] / [Stroke(2., HOME)];
    HomeFilled: [Fill("M0 16V4.5L8 0L16 4.5V16H9.25V11H6.75V16H0Z")]
        / [Fill("M2 21.5V7.6Q2 6.4 3 5.8L11 1.3Q12 .8 13 1.3L21 5.8Q22 6.4 22 7.6V21.5Q22 22 21.5 22H14.5Q14 22 14 21.5V15H10V21.5Q10 22 9.5 22H2.5Q2 22 2 21.5Z")];
    BrowseFilled: [Fill("M3 1H13V4H3ZM0 6H16L14 15.5H2ZM6 9V12H10V9Z")]
        / [Fill("M4 .5H20V5.5H4ZM1 8.5H23L20 21.5H4ZM8.5 15A3.5 2.5 0 1 0 15.5 15A3.5 2.5 0 1 0 8.5 15Z")];
    Browse: [Flat(1.5, "M3 4V1H13V4M1 6.5H15L13 14.75H3Z"), Fill("M8 9A1.5 1.5 0 1 1 8 12A1.5 1.5 0 1 1 8 9Z")]
        / [Flat(2., "M5 5.5V1.5H19V5.5M2.5 9.5H21.5L19.5 20.5H4.5Z"), Fill("M9 15A3 2.7 0 1 1 15 15A3 2.7 0 1 1 9 15Z")];
    Library: [Stroke(1.5, "M1 1V15M5 1V15M9 1L15 4V15H9Z")] / [Stroke(2., "M3 3V21M9 3V21M15 3L21 6.5V21H15Z")];
    PanelOpen: [Stroke(1.5, "M.75 .75H15.25V15.25H.75ZM5.5 1V15M9.5 6L11.5 8L9.5 10")];
    PanelClose: [Stroke(1.5, "M.75 .75H15.25V15.25H.75ZM5.5 1V15M11.5 6L9.5 8L11.5 10")];
    Bell: [Stroke(1.5, BELL), CLAPPER];
    BellFilled: [Stroke(1.5, BELL), Fill(BELL), CLAPPER];
    Friends: [Stroke(1.5, "M4.1 9.4H.75Q.75 8 2 7.4L3.2 6.6V5.9C2.5 5.2 2.4 4.2 2.4 3.7C2.4 2.4 3.3 1.75 4.4 1.75S6.3 2.5 6.3 3.7C6.3 4.4 6 5.2 5.3 6M11.9 9.4H15.25Q15.25 8 14 7.4L12.8 6.6V5.9C13.5 5.2 13.6 4.2 13.6 3.7C13.6 2.4 12.7 1.75 11.6 1.75S9.7 2.5 9.7 3.7C9.7 4.4 10 5.2 10.7 6M6.9 12.4V11.9C6.2 11.2 6 10.3 6 9.8C6 8.5 6.8 7.9 8 7.9S10 8.5 10 9.8C10 10.3 9.8 11.2 9.1 11.9V12.4L10.6 13.3Q11.5 13.9 11.5 15.25H4.5Q4.5 13.9 5.4 13.3Z")];
    FriendsFilled: [Fill("M0 10Q0 7 2 6.5C0 3 2 1 4 1Q8 1 7 5Q4 6 4 10ZM16 10Q16 7 14 6.5C16 3 14 1 12 1Q8 1 9 5Q12 6 12 10ZM4 16Q4 13 6 12C3 5 13 5 10 12Q12 13 12 16Z")];
    ChevronLeft: [Stroke(1.5, "M11.5 1L4.5 8L11.5 15")] / [Stroke(2., "M15.5 3L6.5 12L15.5 21")];
    ChevronRight: [Stroke(1.5, "M4.5 1L11.5 8L4.5 15")] / [Stroke(2., "M8.5 3L17.5 12L8.5 21")];
    ChevronUp: [Stroke(1.5, "M1 11.5L8 4.5L15 11.5")] / [Stroke(2., "M3 16L12 7L21 16")];
    ArrowDown: [Fill("M2.6 5.4H13.4L8 10.8Z")];
    ChevronDown: [Stroke(1.5, "M1 4.5L8 11.5L15 4.5")] / [Stroke(2., "M3 8L12 17L21 8")];
    CaretDown: [Fill("M2 6H14L8 12Z")];
    Close: [Stroke(1.5, "M2.6 2.6L13.4 13.4M2.6 13.4L13.4 2.6")] / [Stroke(2., "M3.6 3.6L20.4 20.4M3.6 20.4L20.4 3.6")];
    CloseThin: [Stroke(1., "M3.2 3.2L12.8 12.8M3.2 12.8L12.8 3.2")] / [Stroke(1., "M3.1 3.1L20.9 20.9M3.1 20.9L20.9 3.1")];
    Plus: [Stroke(1.5, "M1 8H15M8 1V15")] / [Stroke(2., "M3 12H21M12 3V21")];
    Minus: [Stroke(1.5, "M1 8H15")] / [Stroke(2., "M3 12H21")];
    Check: [Stroke(1.5, "M1 8L5.75 12.75L15 3.5")] / [Stroke(2., "M2 12L9 19L22 5")];
    BoxCheck: [Stroke(2., "M3.4 8.2L6.7 11.4L12.7 4.8")];
    Expand: [Stroke(1.5, "M1.25 11.25V14.75H4.75M1.25 14.75L6 10M10 6L14.75 1.25M11.25 1.25H14.75V4.75")];
    Collapse: [Stroke(1.5, "M2.5 10H6V13.5M6 10L1.25 14.75M14.75 1.25L10 6M10 2.5V6H13.5")];
    List: [GRIP, BARS];
    Compact: [Flat(1.5, "M.5 3.25H15.5M.5 8H15.5M.5 12.75H15.5")];
    GridSmall: [Flat(3., "M1 2.5H4M6.5 2.5H9.5M12 2.5H15M1 8H4M6.5 8H9.5M12 8H15M1 13.5H4M6.5 13.5H9.5M12 13.5H15")];
    Grid: [Flat(1.5, "M1.75 1.75H6.25V6.25H1.75ZM9.75 1.75H14.25V6.25H9.75ZM1.75 9.75H6.25V14.25H1.75ZM9.75 9.75H14.25V14.25H9.75Z")];
    Sort: [Flat(1.5, "M1 3H15M1 8H11M1 13H7")];
    Ascending: [Stroke(1.5, "M8 15.2V1.2M1 8.1L8 1.1L15 8.1")];
    Descending: [Stroke(1.5, "M8 .8V14.8M1 7.9L8 14.9L15 7.9")];
    SortUp: [Fill("M2 11L8 5L14 11Z")];
    SortDown: [Fill("M2 5L8 11L14 5Z")];
    Grip: [Flat(1.5, "M2 5.5H14M2 10.5H14")];
    Pin: [Fill("M0 5.75L5 4.4L8.8 .6Q10.2-.7 11.7 .5L15.5 4.3Q16.7 5.8 15.4 7.2L11.6 11L10.25 16Z"), Stroke(1.5, "M.75 15.25L6 10")];
    Unpin: [Stroke(1.5, "M1 1L15 15M.75 15.25L6 10M3.75 5.5L1.5 6L10 14.5L10.5 12.25M7 4L10.5 .75L15.25 5.5L12 9")];
    Folder: [Stroke(1.5, FOLDER)];
    FolderFilled: [Fill(FOLDER), Stroke(1.5, FOLDER)];
    FolderPlus: [Stroke(1.5, FOLDER), Flat(1.5, "M5 9H11M8 6V12")];
    MusicVideo: [Stroke(1.5, "M.75 1.75H15.25V14.25H.75Z"), Fill("M6 5L11 8L6 11Z")];
    Music: [Stroke(1.5, "M5 12V3L15 1V10M5 6L15 4"), Fill("M5.75 12A2.9 2.6 0 1 1 0 13A2.9 2.6 0 1 1 5.75 12M15.75 10A2.9 2.6 0 1 1 10 11A2.9 2.6 0 1 1 15.75 10")];
    PlaylistContext: [Flat(1.5, "M4.75 12.25V0.75H14.25V12.25"), Stroke(1.5, "M4.75 12.25A2 2 0 1 1 0.75 12.25A2 2 0 1 1 4.75 12.25ZM14.25 12.25A2 2 0 1 1 10.25 12.25A2 2 0 1 1 14.25 12.25Z")];
    Note: [Stroke(1.5, "M9 12V1L14 3"), Fill("M9.75 12A3.7 3.1 0 1 1 2.5 13A3.7 3.1 0 1 1 9.75 12Z")];
    Album: [RING, Stroke(1.5, "M8 6A2 2 0 1 1 8 10A2 2 0 1 1 8 6Z")];
    AlbumFilled: [Stroke(5., "M8 2.5A5.5 5.5 0 1 1 8 13.5A5.5 5.5 0 1 1 8 2.5Z"), Fill("M8 6.6A1.4 1.4 0 1 1 8 9.4A1.4 1.4 0 1 1 8 6.6Z")];
    Artist: [Stroke(1.5, PERSON)];
    ArtistImage: [Stroke(1.5, SINGER), NOTE];
    ArtistImageFilled: [Stroke(1.5, SINGER), Fill(SINGER), NOTE];
    User: [Stroke(1.5, PERSON)];
    UserNote: [Flat(1.5, "M9 9.4C8.4 9 8.3 8.3 8.7 8C10.2 6.5 10.25 5.5 10.25 4.4A3.15 3.25 0 1 0 3.95 4.4C3.95 5.5 4 6.5 5.4 8C5.9 8.6 5.6 9 5.2 9.2C3 10.3 1.1 11 1.1 13.9H9.2"), Stroke(1.5, "M13.8 6.7V11.9A1.35 1.35 0 1 1 11.1 11.9A1.35 1.35 0 1 1 13.8 11.9")];
    UserFilled: [Stroke(1.5, PERSON), Fill(PERSON)];
    Podcast: [Stroke(1.5, "M4 14A7.25 7.25 0 1 1 12 14M5 10.5A4 4 0 1 1 11 10.5M8 11V15.25"), Fill("M8 6.5A1.5 1.5 0 1 1 8 9.5A1.5 1.5 0 1 1 8 6.5Z")];
    Mic: [Stroke(1.5, "M5.5 3.25A2.5 2.5 0 0 1 10.5 3.25V7.25A2.5 2.5 0 0 1 5.5 7.25ZM2.5 7.25A5.5 5.5 0 0 0 13.5 7.25M8 12.75V15.25")];
    Book: [Stroke(1.5, "M8 4Q5 1.5 1 2V13Q5 12.5 8 15Q11 12.5 15 13V2Q11 1.5 8 4V15")];
    StarFilled: [Fill("M8.00 0.30L10.29 5.44L15.89 6.04L11.71 9.81L12.88 15.31L8.00 12.50L3.12 15.31L4.29 9.81L0.11 6.04L5.71 5.44Z")];
    Star: [Stroke(1.25, "M8.0 1.7L9.76 6.17L14.56 6.47L10.85 9.53L12.06 14.18L8.0 11.6L3.94 14.18L5.15 9.53L1.44 6.47L6.24 6.17Z")];
    Video: [Stroke(1.5, "M1 3H10V13H1ZM10 6.5L15 3.5V12.5L10 9.5")];
    Explicit: [Fill("M5.17 3H10.83V4.82H7.37V7.18H10.5V9H7.37V11.18H10.83V13H5.17Z")];
    Verified: [Fill("M8 0L10 1.5L12.3 1.2L13.3 3.4L15.4 4.6L15 7L16 9L14.3 10.7L14 13L11.7 13.5L10.3 15.7L8 15L5.7 15.7L4.3 13.5L2 13L1.7 10.7L0 9L1 7L.6 4.6L2.7 3.4L3.7 1.2L6 1.5Z"), Cut(TICK)];
    LockFilled: [Fill("M3 6.75H13A1 1 0 0 1 14 7.75V13.75A1 1 0 0 1 13 14.75H3A1 1 0 0 1 2 13.75V7.75A1 1 0 0 1 3 6.75Z"), Stroke(1.33, "M4.67 7V4.75A3.33 3.33 0 0 1 11.33 4.75V7")];
    Lock: [Stroke(1.5, "M1.75 8.75Q1.75 7.75 2.75 7.75H13.25Q14.25 7.75 14.25 8.75V14.25Q14.25 15.25 13.25 15.25H2.75Q1.75 15.25 1.75 14.25ZM4.75 7.75V4A3.25 3.25 0 0 1 11.25 4V7.75")];
    Globe: [RING, Stroke(1.5, "M1 8H15M8 1Q1.5 8 8 15Q14.5 8 8 1")];

    Share: [Flat(1.5, "M5 6H2V15H14V6H11M8 10V1M4.5 4.5L8 1L11.5 4.5")]
        / [Flat(2., "M7.5 9H4V21H20V9H16.5M12 13V2M8 6L12 2L16 6")];
    Link: [Stroke(1.5, "M8 4L10 2A3 3 0 0 1 14 6L12 8M8 12L6 14A3 3 0 0 1 2 10L4 8M5.5 10.5L10.5 5.5")];
    Copy: [Stroke(1.5, "M5 5H15V15H5ZM1 11V1H11")];
    Trash: [Flat(1.5, "M.5 3.25H15.5M5.5 3V.75H10.5V3M2.5 3.5L3.5 15H12.5L13.5 3.5M6.25 6V12.5M9.75 6V12.5")];
    Pencil: [Stroke(1.5, "M1 15L2 11L12 1L15 4L5 14ZM10 3L13 6")];
    PencilLong: [Stroke(1.5, "M1 15L1.9 11.2L11.7 1.4Q13 .2 14.3 1.5Q15.7 2.9 14.5 4.2L4.7 14Z")];
    Mix: [Flat(1.5, "M4.2 .5V10M4.2 13.2V15.5M11.8 .5V6M11.8 9.2V15.5"), Flat(2.2, "M1 10H7.4M8.6 6H15")]
        / [Flat(2., "M7 2V13M7 18.2V22M17 2V7M17 12V22"), Flat(4.2, "M3 14.1H11M13 8.25H21")];
    PersonPlus: [Stroke(1.5, "M3 1V6M.5 3.5H5.5"), Stroke(1.5, "M9.7 2.2C6.5 2.2 5.5 5.7 7.7 8.2V8.8C7.7 10.3 4 10.1 4 13.9H15.3C15.3 10.1 11.6 10.3 11.6 8.8V8.2C13.9 5.7 12.9 2.2 9.7 2.2Z")]
        / [Stroke(2., "M4 0V8M0 4H8"), Stroke(2., "M14.5 3.25C9.7 3.25 8.2 8.5 11.6 12.3V13.2C11.6 15.4 6 15.2 6 20.8H23C23 15.2 17.4 15.4 17.4 13.2V12.3C20.8 8.5 19.3 3.25 14.5 3.25Z")];
    VideoBadge: [Stroke(1.5, "M1.75 1.75H14.25Q15.25 1.75 15.25 2.75V13.25Q15.25 14.25 14.25 14.25H1.75Q.75 14.25 .75 13.25V2.75Q.75 1.75 1.75 1.75Z"), Fill("M6 5L11.2 8L6 11Z")];
    Radio: [Stroke(1.5, "M3 3A7 7 0 0 0 3 13M13 3A7 7 0 0 1 13 13M5.4 5.4A3.7 3.7 0 0 0 5.4 10.6M10.6 5.4A3.7 3.7 0 0 1 10.6 10.6"), Fill("M8 6.5A1.5 1.5 0 1 1 8 9.5A1.5 1.5 0 1 1 8 6.5Z")];
    Credits: [Stroke(1.5, "M.75 2H15.25V14H.75ZM5.5 5A1.5 1.5 0 1 1 5.5 8A1.5 1.5 0 1 1 5.5 5ZM3 11Q5.5 8 8 11M10 6H13M10 10H13")];
    SleepTimer: [Stroke(1.5, "M8 3.75A5.75 5.75 0 1 1 8 15.25A5.75 5.75 0 1 1 8 3.75ZM8 .75V3.75M8 7V10"), Flat(1.5, "M4 .75H12")];
    Jam: [Stroke(1.5, "M10 .75Q14 2 15.25 6M.75 10Q2 14 6 15.25"), Fill("M7 12Q7.2 10.5 9 10V9C6 4 14 4 11 9V10Q12.8 10.5 13 12ZM3 10Q3.2 8.5 5 8V7C2 2 9 2 7 6Q6 7 6.5 9L5.5 10Z")];
    Adjust: [Flat(1.5, "M4 2V9M4 12V14M12 2V4M12 7V14"), Stroke(2.5, "M2.5 9.5H5.5M10.5 6.5H13.5")];
    Settings: [Stroke(1.3, "M6.21 2.80L6.67 0.82L9.33 0.82L9.79 2.80L10.95 3.36L12.78 2.48L14.44 4.56L13.18 6.16L13.47 7.41L15.29 8.30L14.70 10.89L12.67 10.90L11.87 11.91L12.31 13.89L9.92 15.04L8.64 13.46L7.36 13.46L6.08 15.04L3.69 13.89L4.13 11.91L3.33 10.90L1.30 10.89L0.71 8.30L2.53 7.41L2.82 6.16L1.56 4.56L3.22 2.48L5.05 3.36ZM8 5.3A2.7 2.7 0 1 1 8 10.7A2.7 2.7 0 1 1 8 5.3Z")];
    Submenu: [Fill("M6 2L12 8L6 14Z")];
    BarUp: [Fill("M7 5.3Q8 3.8 9 5.3L12 9.3Q12.8 11.5 11.5 11.5H4.5Q3.2 11.5 4 9.3Z")];
    BarDown: [Fill("M7 10.7Q8 12.2 9 10.7L12 6.7Q12.8 4.5 11.5 4.5H4.5Q3.2 4.5 4 6.7Z")];
    // These two stand in white and green on the cover of the list they belong to.
    LikedTile: [Fill("M8 10.6L5.8 8.4C4.1 6.7 6.5 4.6 8 6.2C9.5 4.6 11.9 6.7 10.2 8.4Z")];
    EpisodesTile: [Fill("M5.2 4H10.8V11.6L8 10.4L5.2 11.6Z")];
    AddToQueue: [Flat(1.5, "M0 3H6M3 0V6M2 10H16M2 14.25H16M8 1.75H13.5A1.75 1.75 0 0 1 13.5 5.25H8")];
    NewPlaylist: [Flat(1.5, "M0 3H6M3 0V6M8 3H14.5V12.5M5 7V12.5"), Stroke(1.5, "M5 12.5A2 2 0 1 1 1 12.5A2 2 0 1 1 5 12.5ZM14.5 12.5A2 2 0 1 1 10.5 12.5A2 2 0 1 1 14.5 12.5Z")];
    Clock: [RING, Flat(1.5, "M8 3V8H12")] / [LARGE_RING, Flat(2., "M12 5V12H18")];
    Facebook: [DISK, Cut("M6.9 16.1V9.9H5.2V7.8H6.9V6.4Q6.9 3.8 9.6 3.8H10.9V5.6H10Q9 5.6 9 6.6V7.8H10.8L10.5 9.9H9V16.1Z")];
    X: [Stroke(1.2, "M1.9 1.6H4.9L14.1 14.4H11.1Z"), Flat(1.2, "M13.9 1.2L9 6.9M6.9 9.3L2.1 14.8")];
    Instagram: [Stroke(1.5, "M4.5 .75H11.5A3.75 3.75 0 0 1 15.25 4.5V11.5A3.75 3.75 0 0 1 11.5 15.25H4.5A3.75 3.75 0 0 1 .75 11.5V4.5A3.75 3.75 0 0 1 4.5 .75ZM8 4.75A3.25 3.25 0 1 1 8 11.25A3.25 3.25 0 1 1 8 4.75Z"), Fill("M12.2 2.9A.9 .9 0 1 1 12.2 4.7A.9 .9 0 1 1 12.2 2.9Z")];
    SoundBetter: [Stroke(1.5, "M6 6.6Q5.3 5.6 3.8 5.6Q1.8 5.6 1.8 7.2Q1.8 8.6 3.9 8.9Q6.1 9.2 6.1 10.8Q6.1 12.4 3.9 12.4Q2.1 12.4 1.4 11.2M9.2 2.6V12.3M9.2 9A2.7 3.3 0 1 1 9.2 9.1")];
    WhatsApp: [Stroke(1.4, "M8.3 1.4A6.4 6.4 0 1 1 5.2 13.4L1.6 14.5L2.7 10.9A6.4 6.4 0 0 1 8.3 1.4Z"), Stroke(1.9, "M6 5.6Q6.1 7.6 7.3 8.8T10.6 10.2")];
    TikTok: [Flat(1.9, "M9.2 .8V10.6A3.6 3.6 0 1 1 5.6 7M9.2 1A4.4 4.4 0 0 0 14 5.1")];
    ExternalLink: [Flat(1.5, "M6 2.75H1.75V15.25H13.3V9M9.5 1.75H14.25V6.5M14 2L6.7 9.4")];
    Warning: [Stroke(1.5, "M8 1L15.25 14.5H.75ZM8 6V9M8 11.5v.1")];
    Help: [RING, Flat(1.5, "M5.9 6.2A2.1 2.1 0 1 1 8.9 8.1Q8 8.5 8 9.4"), Fill("M8 10.6A.9 .9 0 1 1 8 12.4A.9 .9 0 1 1 8 10.6Z")];
    Info: [RING, Stroke(1.5, "M8 4v.15M8 7V12")];
    Ban: [RING, Flat(1.5, "M3 3L13 13")];
    MapPin: [Stroke(1.5, "M8 .75A5.6 5.6 0 0 0 2.4 6.35C2.4 9.9 5.4 12.6 8 15.2C10.6 12.6 13.6 9.9 13.6 6.35A5.6 5.6 0 0 0 8 .75Z"), Stroke(1.5, "M8 4.25A2.1 2.1 0 1 1 8 8.45A2.1 2.1 0 1 1 8 4.25Z")]
        / [Stroke(2., "M12 2A8 8 0 0 0 4 10C4 14.9 8.4 18.4 12 22C15.6 18.4 20 14.9 20 10A8 8 0 0 0 12 2Z"), Stroke(2., "M12 7A3 3 0 1 1 12 13A3 3 0 1 1 12 7Z")];
    Venue: [Stroke(1.5, "M1.5 14.5V6L8 1.5L14.5 6V14.5Z"), Stroke(1.5, "M6 11.5V6.75H10.25V10.75"), Fill("M5 10A1.5 1.5 0 1 1 5 13A1.5 1.5 0 1 1 5 10ZM9.25 9.25A1.5 1.5 0 1 1 9.25 12.25A1.5 1.5 0 1 1 9.25 9.25Z")]
        / [Stroke(2., "M2.5 22V8.75L12 2.25L21.5 8.75V22Z"), Stroke(2., "M9.25 17V10.25H15.5V16"), Fill("M7.75 14.75A2.25 2.25 0 1 1 7.75 19.25A2.25 2.25 0 1 1 7.75 14.75ZM14 13.75A2.25 2.25 0 1 1 14 18.25A2.25 2.25 0 1 1 14 13.75Z")];
    Ticket: [Stroke(1.5, "M.75 3.25H15.25V6.1A1.95 1.95 0 0 0 15.25 9.9V12.75H.75V9.9A1.95 1.95 0 0 0 .75 6.1Z"), Flat(1.5, "M10.25 5.4V6.6M10.25 9.4V10.6")]
        / [Stroke(2., "M2 5H22V9.2A2.9 2.9 0 0 0 22 14.8V19H2V14.8A2.9 2.9 0 0 0 2 9.2Z"), Flat(2., "M15 8V10M15 14V16")];
    Calendar: [Stroke(1.5, "M1.25 2.75H14.75V14.75H1.25ZM1.25 6.5H14.75"), Flat(1.5, "M4.75 .75V4M11.25 .75V4")]
        / [Stroke(2., "M3 4H21V21H3ZM3 9.5H21"), Flat(2., "M8 1.5V6M16 1.5V6")];
    PlayNext: [Fill("M1 0L7 3.5L1 7Z"), Flat(1.5, "M9 3.5H15M1 9.25H15M1 14.25H15")];
    AddToPlaylist: [Flat(1.5, "M1 2H15M1 7H8M1 12H6M8 11.5H16M12 7.5V15.5")];
    Select: [Flat(1.5, "M.5 3L3 5.5L7 1.5M.5 11L3 13.5L7 9.5M9 4H15M9 12H15")];
    ToTop: [Flat(1.5, "M1 1H15M8 15V5M3.5 9.5L8 5L12.5 9.5")];
    ToBottom: [Flat(1.5, "M1 15H15M8 1V11M3.5 6.5L8 11L12.5 6.5")];
    Flag: [Stroke(1.5, "M1 15V2Q4 0 8 2T15 2V10Q12 12 8 10T1 10")];
    History: [Stroke(1.5, "M1 2V6H5M1.5 6A7 7 0 1 1 2 11M8 4V8L11 10")];
    Speed: [Stroke(1.5, "M3 13A7 7 0 1 1 13 13M8 9L11.5 5.5"), Fill("M8 7.5A1.5 1.5 0 1 1 8 10.5A1.5 1.5 0 1 1 8 7.5Z")];
    Desktop: [Stroke(1.5, "M.75 2H15.25V11H.75ZM5 14H11")]
        / [Stroke(2., "M4 4.5Q4 3 5.5 3H18.5Q20 3 20 4.5V14.5Q20 16 18.5 16H5.5Q4 16 4 14.5Z"), Flat(2., "M.2 21H23.8")];
    Wifi: [Stroke(1.4, "M1.3 5.6A10 10 0 0 1 14.7 5.6M3.2 8A7 7 0 0 1 12.8 8M5.2 10.2A4 4 0 0 1 10.8 10.2"), Fill("M6 11.9Q8 10.2 10 11.9L8 14Z")]
        / [Stroke(2., "M2.2 8.6A15.1 15.1 0 0 1 21.8 8.6M4.7 11.7A11.2 11.2 0 0 1 19.3 11.7M7.6 14.9A6.3 6.3 0 0 1 16.4 14.9"), Fill("M9 17.5Q12 14.8 15 17.5L12 20.5Z")];
    Power: [Stroke(1.5, "M5 2.2A6.7 6.7 0 1 0 11 2.2M8 .3V7.2")]
        / [Stroke(2., "M7.8 3.2A10 10 0 1 0 16.2 3.2"), Flat(2., "M12 0V11")];
    Phone: [Stroke(1.5, "M5.25 1.25H10.75Q12.25 1.25 12.25 2.75V13.25Q12.25 14.75 10.75 14.75H5.25Q3.75 14.75 3.75 13.25V2.75Q3.75 1.25 5.25 1.25Z"), Fill("M8 11.35A0.9 0.9 0 1 1 8 13.15A0.9 0.9 0 1 1 8 11.35Z")]
        / [Stroke(2., "M8 3H16Q18 3 18 5V19Q18 21 16 21H8Q6 21 6 19V5Q6 3 8 3Z"), Fill("M12 16.5A1.25 1.25 0 1 1 12 19A1.25 1.25 0 1 1 12 16.5Z")];
    Speaker: [Stroke(1.5, "M4.75 0.9H11.25Q12.75 0.9 12.75 2.4V13.6Q12.75 15.1 11.25 15.1H4.75Q3.25 15.1 3.25 13.6V2.4Q3.25 0.9 4.75 0.9Z"), Stroke(1.5, "M8 7.7A2.2 2.2 0 1 1 8 12.1A2.2 2.2 0 1 1 8 7.7Z"), Fill("M8 3.4A1 1 0 1 1 8 5.4A1 1 0 1 1 8 3.4Z")]
        / [Stroke(2., "M8 3H16Q18 3 18 5V19Q18 21 16 21H8Q6 21 6 19V5Q6 3 8 3Z"), Stroke(2., "M12 12A2.5 2.5 0 1 1 12 17A2.5 2.5 0 1 1 12 12Z"), Fill("M12 6A1.25 1.25 0 1 1 12 8.5A1.25 1.25 0 1 1 12 6Z")];
    Headphones: [Stroke(1.5, "M1 11V8A7 7 0 0 1 15 8V11M1 9H4V15H1ZM12 9H15V15H12Z")]
        / [Stroke(2., "M3 17V12A9 9 0 0 1 21 12V17M3 14H7V21H5Q3 21 3 19ZM21 14H17V21H19Q21 21 21 19Z")];
    Cast: [Stroke(1.5, "M1.25 5.25V4Q1.25 2.75 2.5 2.75H13.5Q14.75 2.75 14.75 4V12Q14.75 13.25 13.5 13.25H9.75M1.25 8.25A5 5 0 0 1 6.25 13.25"), Fill("M.5 11A3 3 0 0 1 3.5 14H.5Z")]
        / [Stroke(2., "M2 8V6Q2 4 4 4H20Q22 4 22 6V18Q22 20 20 20H14.5M2 12.25A7.75 7.75 0 0 1 9.75 20"), Fill("M1 16.5A4.5 4.5 0 0 1 5.5 21H1Z")];
    Car: [Stroke(1.5, "M2.5 7L4 3H12L13.5 7M1 7H15V12H1ZM2.75 12V14.25M13.25 12V14.25"), Fill("M4 8.6A0.9 0.9 0 1 1 4 10.4A0.9 0.9 0 1 1 4 8.6Z"), Fill("M12 8.6A0.9 0.9 0 1 1 12 10.4A0.9 0.9 0 1 1 12 8.6Z")]
        / [Stroke(2., "M4 11L6.2 5H17.8L20 11M2 11H22V18H2ZM5 18V21M19 18V21"), Fill("M6.5 13.25A1.25 1.25 0 1 1 6.5 15.75A1.25 1.25 0 1 1 6.5 13.25Z"), Fill("M17.5 13.25A1.25 1.25 0 1 1 17.5 15.75A1.25 1.25 0 1 1 17.5 13.25Z")];
    Watch: [Stroke(1.5, "M5.25 4H10.75Q12.75 4 12.75 6V10Q12.75 12 10.75 12H5.25Q3.25 12 3.25 10V6Q3.25 4 5.25 4Z"), Stroke(1.5, "M5.25 4L5.75 1H10.25L10.75 4M5.25 12L5.75 15H10.25L10.75 12")]
        / [Stroke(2., "M8 6.5H16Q19 6.5 19 9.5V14.5Q19 17.5 16 17.5H8Q5 17.5 5 14.5V9.5Q5 6.5 8 6.5Z"), Stroke(2., "M8 6.5L8.7 2H15.3L16 6.5M8 17.5L8.7 22H15.3L16 17.5")];
    Console: [Stroke(1.5, "M4.5 4H11.5Q14 4 14.6 7L15.2 10.5Q15.4 13 13.4 13Q12.2 13 11 11H5Q3.8 13 2.6 13Q.6 13 .8 10.5L1.4 7Q2 4 4.5 4Z"), Flat(1.5, "M5.25 5.75V9.25M3.5 7.5H7"), Fill("M11 6.5A1 1 0 1 1 11 8.5A1 1 0 1 1 11 6.5Z")]
        / [Stroke(2., "M7 6H17Q20.6 6 21.4 10L22.2 15Q22.6 19 19.8 19Q18 19 16.4 16H7.6Q6 19 4.2 19Q1.4 19 1.8 15L2.6 10Q3.4 6 7 6Z"), Flat(2., "M8 8.5V13.5M5.5 11H10.5"), Fill("M16 9.6A1.4 1.4 0 1 1 16 12.4A1.4 1.4 0 1 1 16 9.6Z")];
    Receiver: [Stroke(1.5, "M2.25 4H13.75Q15.25 4 15.25 5.5V10.5Q15.25 12 13.75 12H2.25Q0.75 12 0.75 10.5V5.5Q0.75 4 2.25 4Z"), Stroke(1.5, "M11 6.4A1.6 1.6 0 1 1 11 9.6A1.6 1.6 0 1 1 11 6.4Z"), Flat(1.5, "M3.25 8H6.75")]
        / [Stroke(2., "M4 6H20Q22 6 22 8V16Q22 18 20 18H4Q2 18 2 16V8Q2 6 4 6Z"), Stroke(2., "M16.5 9.6A2.4 2.4 0 1 1 16.5 14.4A2.4 2.4 0 1 1 16.5 9.6Z"), Flat(2., "M5.5 12H11M5 21H8M16 21H19")];
    Television: [Stroke(1.5, "M2.25 2.25H13.75Q15.25 2.25 15.25 3.75V10Q15.25 11.5 13.75 11.5H2.25Q0.75 11.5 0.75 10V3.75Q0.75 2.25 2.25 2.25Z"), Flat(1.5, "M4.5 14.25H11.5")]
        / [Stroke(2., "M4 4H20Q22 4 22 6V15Q22 17 20 17H4Q2 17 2 15V6Q2 4 4 4Z"), Flat(2., "M7 21H17")];
    Tablet: [Stroke(1.5, "M3.75 1.25H12.25Q13.75 1.25 13.75 2.75V13.25Q13.75 14.75 12.25 14.75H3.75Q2.25 14.75 2.25 13.25V2.75Q2.25 1.25 3.75 1.25Z"), Fill("M8 11.35A0.9 0.9 0 1 1 8 13.15A0.9 0.9 0 1 1 8 11.35Z")]
        / [Stroke(2., "M6 3H18Q20 3 20 5V19Q20 21 18 21H6Q4 21 4 19V5Q4 3 6 3Z"), Fill("M12 16.5A1.25 1.25 0 1 1 12 19A1.25 1.25 0 1 1 12 16.5Z")];
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_drawing_has_ink_and_negative_space_at_each_scale() {
        for &icon in Icon::ALL {
            for size in [16, 24, 32] {
                let paths = icon.paths(size as f32);
                assert_eq!(paths.name, icon.name());
                for px in [size, size * 5 / 4, size * 3 / 2] {
                    let (mask, w, h) = paths.rasterize(px);
                    assert_eq!((w, h), (px, px));
                    // A centered 1.5 px stroke covers 75% of two adjacent rows.
                    assert!(mask.contains(&0) && mask.iter().any(|&v| v >= 180), "{icon:?} at {px}");
                }
            }
        }
    }

    #[test]
    fn small_dots_are_not_lost() {
        // The grid of the drawing and the places of its dots.
        let dots: [(Icon, f32, &[[f32; 2]]); 7] = [
            (Icon::More, 16., &[[1.5, 8.], [8., 8.], [14.5, 8.]]),
            (Icon::More, 24., &[[4.5, 12.], [12., 12.], [19.5, 12.]]),
            (Icon::Devices, 16., &[[11., 10.]]),
            (Icon::Podcast, 16., &[[8., 8.]]),
            (Icon::Radio, 16., &[[8., 8.]]),
            (Icon::Speed, 16., &[[8., 9.]]),
            (Icon::Speaker, 16., &[[8., 4.]]),
        ];
        let mut lost = Vec::new();
        for (icon, grid, places) in dots {
            let paths = icon.paths(grid);
            assert_eq!(paths.grid as f32, grid);
            // Every size that a scale of the display or a grown button makes of it.
            for px in 14..=48 {
                let alpha = paths.rasterize(px).0;
                for place in places {
                    let [x, y] = place.map(|v| ((v * px as f32 / grid) as usize).min(px as usize - 1));
                    if alpha[y * px as usize + x] < 110 {
                        lost.push((icon, px, *place));
                    }
                }
            }
        }
        assert!(lost.is_empty(), "{lost:?}");
    }

    #[test]
    fn optical_sizes_are_independent_of_pixel_density() {
        let small = Icon::Play.paths(16.);
        let large = Icon::Play.paths(24.);
        assert_eq!((small.grid, large.grid), (16, 24));
        assert_ne!(small.rasterize(24), large.rasterize(24));
        assert_eq!(Icon::PlusCircle.paths(16.).rasterize(16).0[8 * 16 + 8], 255);
        assert!(Icon::CheckCircle.paths(16.).rasterize(16).0[10 * 16 + 6] < 32);
    }
}
