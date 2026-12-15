//! Tolerant enumerations.
//!
//! Spec §1: "[The client] MUST treat unknown values in enumerations as 'not supported'
//! without aborting." Every enumeration of this crate is therefore created with
//! [`open_enum!`](crate::open_enum): known values become variants, everything
//! else ends up in `Unknown(String)` and is preserved on serialization.

/// Creates a tolerant, string-based enumeration with an `Unknown(String)` variant.
///
/// The generated enumeration implements `Serialize`, `Deserialize`, `Display`,
/// `FromStr` (infallible), `as_str()` and `is_known()`.
///
/// ```
/// fsip_protocol::open_enum! {
///     /// Example.
///     pub enum Color { Red => "red", Green => "green" }
/// }
/// let c: Color = serde_json::from_str("\"blue\"").unwrap();
/// assert!(!c.is_known());
/// assert_eq!(c.as_str(), "blue");
/// ```
#[macro_export]
macro_rules! open_enum {
    (
        $(#[$meta:meta])*
        $vis:vis enum $name:ident {
            $( $(#[$vmeta:meta])* $variant:ident => $wire:literal ),+ $(,)?
        }
    ) => {
        $(#[$meta])*
        #[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
        #[non_exhaustive]
        $vis enum $name {
            $( $(#[$vmeta])* $variant, )+
            /// Value this implementation does not know (spec §1: "not supported").
            Unknown(::std::string::String),
        }

        impl $name {
            /// All known values in wire notation.
            pub const KNOWN: &'static [&'static str] = &[$($wire),+];

            /// Wire notation of the value.
            pub fn as_str(&self) -> &str {
                match self {
                    $( Self::$variant => $wire, )+
                    Self::Unknown(s) => s.as_str(),
                }
            }

            /// `true` if this implementation knows the value.
            pub fn is_known(&self) -> bool {
                !matches!(self, Self::Unknown(_))
            }

            /// `true` for vendor values with the `x-` prefix (spec §11).
            pub fn is_extension(&self) -> bool {
                self.as_str().starts_with("x-")
            }

            /// Converts a string tolerantly (unknown → `Unknown`).
            pub fn parse(s: &str) -> Self {
                match s {
                    $( $wire => Self::$variant, )+
                    other => Self::Unknown(other.to_owned()),
                }
            }
        }

        impl ::std::str::FromStr for $name {
            type Err = ::std::convert::Infallible;
            fn from_str(s: &str) -> ::std::result::Result<Self, Self::Err> {
                Ok(Self::parse(s))
            }
        }

        impl ::std::fmt::Display for $name {
            fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
                f.write_str(self.as_str())
            }
        }

        impl ::serde::Serialize for $name {
            fn serialize<S: ::serde::Serializer>(&self, s: S) -> ::std::result::Result<S::Ok, S::Error> {
                s.serialize_str(self.as_str())
            }
        }

        impl<'de> ::serde::Deserialize<'de> for $name {
            fn deserialize<D: ::serde::Deserializer<'de>>(d: D) -> ::std::result::Result<Self, D::Error> {
                let s = <::std::borrow::Cow<'de, str> as ::serde::Deserialize>::deserialize(d)?;
                Ok(Self::parse(&s))
            }
        }
    };
}
