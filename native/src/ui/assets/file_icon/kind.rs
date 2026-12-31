//! Shared by the build-time renderer and the runtime texture lookup.
macro_rules! kinds {
    ($($kind:ident),+ $(,)?) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        #[repr(usize)]
        pub(super) enum Kind { $($kind),+ }

        impl Kind {
            pub(super) const ALL: &'static [Self] = &[$(Self::$kind),+];
        }
    };
}

kinds! {
    Folder, Zip, SevenZip, Rar, Tar, Archive, Blank, Text, Document, Sheet, Slide, Pdf, Code,
    Image, Music, Video, Disk, Program, Settings,
}
