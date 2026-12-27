/// A choice the user has. Each line is its name here, its key in the file, its words for the
/// user in Vietnamese and in English, and what else belongs to it. The first is the usual one.
macro_rules! choices {
    ($(#[$meta:meta])* $name:ident { $($(#[$about:meta])* $item:ident $key:literal $words:literal $english:literal,)+ }) => {
        choices! { $(#[$meta])* $name: () { $($(#[$about])* $item $key $words $english (),)+ } }
    };
    ($(#[$meta:meta])* $name:ident: $data:ty { $($(#[$about:meta])* $item:ident $key:literal $words:literal $english:literal $value:expr,)+ }) => {
        $(#[$meta])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        pub enum $name {
            $($(#[$about])* $item,)+
        }

        impl $name {
            pub const ALL: &'static [Self] = &[$(Self::$item),+];
            const LINES: &'static [(&'static str, (&'static str, &'static str), $data)] =
                &[$(($key, ($words, $english), $value)),+];

            pub fn key(self) -> &'static str {
                Self::LINES[self as usize].0
            }

            /// What the user reads.
            pub fn name(self) -> &'static str {
                $crate::speech::told(Self::LINES[self as usize].1)
            }

            pub fn data(self) -> &'static $data {
                &Self::LINES[self as usize].2
            }

            pub fn named(key: &str) -> Option<Self> {
                Self::ALL.iter().copied().find(|one| one.key() == key)
            }

            pub fn read(value: &serde_json::Value) -> Option<Self> {
                Self::named(value.as_str()?)
            }
        }

        impl Default for $name {
            fn default() -> Self {
                Self::ALL[0]
            }
        }
    };
}
