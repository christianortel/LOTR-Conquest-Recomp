//! The MMX instructions that are not simply the low half of an SSE2 one. MMX
//! registers are held in the low halves of vectors; the high halves mean nothing.
use super::{sse, X};

macro_rules! high { ($($n:ident $low:ident)+) => {$( #[inline(always)] pub fn $n(a: X, b: X) -> X { sse::psrldq::<8>(sse::$low(a, b)) } )+}; }
high! { punpckhbw punpcklbw punpckhwd punpcklwd punpckhdq punpckldq }
macro_rules! pack { ($($n:ident)+) => {$( #[inline(always)] pub fn $n(a: X, b: X) -> X {
    let both = sse::punpcklqdq(a, b);
    sse::$n(both, both)
} )+}; }
pack! { packsswb packssdw packuswb }

#[inline(always)] pub fn pmovmskb(b: X) -> u32 { sse::pmovmskb(b) & 0xff }
#[inline(always)] pub fn pshufw<const I: i32>(b: X) -> X { sse::pshuflw::<I>(b, b) }
