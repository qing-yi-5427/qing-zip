//! Explorer documents share the app's Q-shaped zip pull. All lettering is
//! paths, so an installed font or OS language cannot change the bytes.
use std::fmt::Write;

pub struct Type {
    pub name: &'static str,
    start: &'static str,
    end: &'static str,
    letters: &'static str,
    tiny: &'static str,
}

pub const TYPES: &[Type] = &[
    Type {
        name: "zip",
        start: "#238AFA",
        end: "#1947C9",
        letters: "M34 85H52L34 109H53 M64 85V109 M78 109V85H87C100 85 100 100 87 100H78",
        tiny: "ZIP",
    },
    Type {
        name: "7z",
        start: "#4D758D",
        end: "#183B52",
        letters: "M42 85H59L46 109 M68 92H85L68 109H86",
        tiny: "7Z",
    },
    Type {
        name: "rar",
        start: "#A15DEA",
        end: "#6025B2",
        letters: "M28 108V86H36C48 86 48 99 36 99H28 M36 99L45 108 M55 108L63 86H65L73 108 M58 102H70 M84 108V86H92C104 86 104 99 92 99H84 M92 99L101 108",
        tiny: "RAR",
    },
    Type {
        name: "tar",
        start: "#F59329",
        end: "#BA3509",
        letters: "M26 86H45M35.5 86V108 M50 108L59 86H61L70 108 M53 102H67 M83 108V86H91C103 86 103 99 91 99H83 M91 99L101 108",
        tiny: "TAR",
    },
    Type {
        name: "archive",
        start: "#0AACB2",
        end: "#006779",
        letters: "M63 84C81 84 81 109 63 109C45 109 45 84 63 84ZM68 101L78 111",
        tiny: "Q",
    },
];

impl Type {
    pub fn document(&self, size: u32) -> String {
        self.for_surface(size, false)
    }

    /// The same belt and letterforms appear on Explorer, in lists and on
    /// tiles. Only the paper and rim respond to the workbench's surface.
    pub fn for_surface(&self, size: u32, dark: bool) -> String {
        if size == 16 {
            return self.small();
        }
        let Self {
            start,
            end,
            letters,
            ..
        } = self;
        let (top, middle, bottom, rim) = if dark {
            ("#E5EEFC", "#C8D8EF", "#9AB8DD", "#C5D8F6")
        } else {
            ("#FFFFFF", "#F1F6FE", "#BCD0ED", "#96ADCC")
        };
        let teeth = if size > 36 {
            "M51 5H61V11H51Z M59 13H69V19H59Z M51 21H61V27H51Z M59 29H69V35H59Z"
        } else {
            "M48 5H62V14H48Z M58 16H72V25H58Z M48 27H62V36H48Z"
        };
        let weight = if size <= 24 {
            6.6
        } else if size <= 36 {
            6.4
        } else {
            5.8
        };
        let pull = if self.name == "archive" {
            "M60 36V40M55 41Q51 41 51 45L49 59Q49 64 54 64H66Q71 64 71 59L69 45Q69 41 65 41Z"
        } else {
            "M60 36V40M60 40C78 40 78 64 60 64C42 64 42 40 60 40ZM65 57L73 65"
        };
        format!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 128 128" width="128" height="128">
        <defs>
          <linearGradient id="paper" x1=".2" y1="0" x2=".72" y2="1">
            <stop stop-color="{top}"/><stop offset=".52" stop-color="{middle}"/><stop offset="1" stop-color="{bottom}"/>
          </linearGradient>
          <linearGradient id="fold" x1="0" y1=".2" x2=".7" y2="1">
            <stop stop-color="#D4E4FA"/><stop offset="1" stop-color="#9DB8DF"/>
          </linearGradient>
          <linearGradient id="belt" x1=".05" y1="0" x2=".64" y2="1">
            <stop stop-color="{start}"/><stop offset="1" stop-color="{end}"/>
          </linearGradient>
        </defs>
        <path fill="#172D54" opacity=".19" d="M16 73H112V110Q112 125 97 125H31Q16 125 16 110Z"/>
        <path fill="url(#paper)" stroke="{rim}" stroke-width="2.5" stroke-linejoin="round"
            d="M16 90V19Q16 5 30 5H79Q84 5 88 9L107 28Q112 32 112 37V90Z"/>
        <path fill="#708CAF" opacity=".24" d="M80 6L111 38H93Q80 38 80 25Z"/>
        <path fill="url(#fold)" d="M81 5Q85 5 89 9L107 27Q112 32 112 35H93Q81 35 81 23Z"/>
        <path fill="{end}" opacity=".23" d="M53 5H67V45H53Z"/>
        <path fill="url(#belt)" d="{teeth}"/>
        <path d="{pull}" fill="none" stroke="{end}" stroke-width="6" stroke-linecap="round"/>
        <path d="M15 72H113V106Q113 121 98 121H30Q15 121 15 106Z" fill="url(#belt)" stroke="{end}" stroke-opacity=".6" stroke-width="1.5"/>
        <path d="M16 74H112" fill="none" stroke="#FFF" stroke-opacity=".2" stroke-width="1.4"/>
        <path d="M16 74V106Q16 120 30 120H98Q112 120 112 106V74" fill="none" stroke="#fff" stroke-opacity=".21" stroke-width="1.25"/>
        <path d="{letters}" fill="none" stroke="white" stroke-width="{weight}" stroke-linejoin="round" stroke-linecap="round"/>
        </svg>"##
        )
    }

    fn small(&self) -> String {
        let size = 16;
        // At 100% scaling a letter's stem is exactly one physical pixel.
        // Use the five-row face only at this size.
        let mut svg = format!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {size} {size}" width="{size}" height="{size}">
          <defs><linearGradient id="b" x1=".15" y1="0" x2=".6" y2="1">
            <stop stop-color="{}"/><stop offset="1" stop-color="{}"/>
          </linearGradient></defs>
          <g transform="scale({})">
            <path fill="#F1F6FF" stroke="#94ACCC" stroke-linejoin="round" d="M2.5 11V2.5Q2.5.5 4.5.5H10L13.5 4V12Z"/>
            <path fill="#99B5DB" d="M10 .5V3Q10 4 11 4H13.5Z"/>
            <path fill="{}" d="M5 1H7.6V2H5Z M7 2H9V3H7Z M5 3H7.6V4H5Z"/>
            <rect x="5" y="4" width="4" height="3" rx="1.45" fill="none" stroke="{}" stroke-width="1.2"/>
            <rect x=".6" y="7.8" width="14.8" height="7.6" rx="1.6" fill="url(#b)"/>
          </g>"##,
            self.start,
            self.end,
            size as f32 / 16.0,
            self.end,
            self.end
        );
        let x = if self.name == "archive" {
            5
        } else {
            8 - self.tiny.len() as i32 * 2
        };
        let y = 9;
        for (i, ch) in self.tiny.chars().enumerate() {
            let glyph = match ch {
                'Z' => "M0 0H3V1L1 4H3V5H0V4L2 1H0Z",
                'I' => "M0 0H3V1H2V4H3V5H0V4H1V1H0Z",
                'P' => "M0 0H3V3H1V5H0ZM1 1V2H2V1Z",
                'R' => "M0 0H3V3H2L3 5H2L1 3V5H0ZM1 1V2H2V1Z",
                'A' => "M0 5V1L1 0H2L3 1V5H2V3H1V5ZM1 1V2H2V1Z",
                'T' => "M0 0H3V1H2V5H1V1H0Z",
                '7' => "M0 0H3V1L1 5H0L2 1H0Z",
                'Q' => "M1 0H4V1H5V4H4V5H1V4H0V1H1ZM1 1V4H4V1ZM3 3H4V4H5V5H4V4H3Z",
                _ => unreachable!(),
            };
            write!(svg, r#"<path transform="translate({} {y})" fill="white" fill-rule="evenodd" d="{glyph}"/>"#, x+i as i32*4).unwrap();
        }
        svg.push_str("</svg>");
        svg
    }
}
