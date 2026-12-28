//! SSE and SSE2. Each function is named after its instruction and takes the
//! destination register first. Lanes the instruction leaves alone come from it.
use super::X;
use core::arch::x86::*;

macro_rules! i { ($e:expr) => { unsafe { $e } }; }
#[inline(always)] fn pd(x: X) -> __m128d { i!(_mm_castps_pd(x)) }
#[inline(always)] fn dp(x: __m128d) -> X { i!(_mm_castpd_ps(x)) }
#[inline(always)] fn si(x: X) -> __m128i { i!(_mm_castps_si128(x)) }
#[inline(always)] fn is(x: __m128i) -> X { i!(_mm_castsi128_ps(x)) }

#[inline(always)] pub fn zero() -> X { i!(_mm_setzero_ps()) }
/// A register whose low 32 or 64 bits are `v` and whose rest is zero.
#[inline(always)] pub fn low32(v: u32) -> X { is(i!(_mm_cvtsi32_si128(v as i32))) }
#[inline(always)] pub fn low64(v: u64) -> X { is(i!(_mm_set_epi32(0, 0, (v >> 32) as i32, v as i32))) }
/// The same from and to memory.
#[inline(always)] pub unsafe fn load32(a: u32) -> X { i!(_mm_set_ss(super::rf32(a))) }
#[inline(always)] pub unsafe fn load64(a: u32) -> X { dp(i!(_mm_set_sd(super::rf64(a)))) }
#[inline(always)] pub unsafe fn store32(a: u32, x: X) { unsafe { super::wf32(a, _mm_cvtss_f32(x)) } }
#[inline(always)] pub unsafe fn store64(a: u32, x: X) { unsafe { super::wf64(a, _mm_cvtsd_f64(pd(x))) } }
#[inline(always)] pub fn movq(x: X) -> X { is(i!(_mm_move_epi64(si(x)))) }
#[inline(always)] pub fn get32(x: X) -> u32 { i!(_mm_cvtsi128_si32(si(x))) as u32 }
#[inline(always)] pub fn get64(x: X) -> u64 { get32(x) as u64 | (get32(is(i!(_mm_srli_si128::<4>(si(x))))) as u64) << 32 }
#[inline(always)] pub fn high64(x: X) -> u64 { get64(is(i!(_mm_srli_si128::<8>(si(x))))) }
#[inline(always)] pub fn f32_of(x: X) -> f32 { i!(_mm_cvtss_f32(x)) }
#[inline(always)] pub fn f64_of(x: X) -> f64 { i!(_mm_cvtsd_f64(pd(x))) }

macro_rules! ps { ($($n:ident $f:ident)+) => {$( #[inline(always)] pub fn $n(a: X, b: X) -> X { i!($f(a, b)) } )+}; }
macro_rules! pds { ($($n:ident $f:ident)+) => {$( #[inline(always)] pub fn $n(a: X, b: X) -> X { dp(i!($f(pd(a), pd(b)))) } )+}; }
macro_rules! ints { ($($n:ident $f:ident)+) => {$( #[inline(always)] pub fn $n(a: X, b: X) -> X { is(i!($f(si(a), si(b)))) } )+}; }

ps! {
    addps _mm_add_ps subps _mm_sub_ps mulps _mm_mul_ps divps _mm_div_ps minps _mm_min_ps maxps _mm_max_ps
    andps _mm_and_ps andnps _mm_andnot_ps orps _mm_or_ps xorps _mm_xor_ps unpcklps _mm_unpacklo_ps unpckhps _mm_unpackhi_ps
    addss _mm_add_ss subss _mm_sub_ss mulss _mm_mul_ss divss _mm_div_ss minss _mm_min_ss maxss _mm_max_ss
    movss _mm_move_ss movhlps _mm_movehl_ps movlhps _mm_movelh_ps
}
pds! {
    addpd _mm_add_pd subpd _mm_sub_pd mulpd _mm_mul_pd divpd _mm_div_pd minpd _mm_min_pd maxpd _mm_max_pd
    andpd _mm_and_pd andnpd _mm_andnot_pd orpd _mm_or_pd xorpd _mm_xor_pd unpcklpd _mm_unpacklo_pd unpckhpd _mm_unpackhi_pd
    addsd _mm_add_sd subsd _mm_sub_sd mulsd _mm_mul_sd divsd _mm_div_sd minsd _mm_min_sd maxsd _mm_max_sd movsd _mm_move_sd
}
ints! {
    paddsb _mm_adds_epi8 paddsw _mm_adds_epi16 paddusb _mm_adds_epu8 paddusw _mm_adds_epu16
    psubsb _mm_subs_epi8 psubsw _mm_subs_epi16 psubusb _mm_subs_epu8 psubusw _mm_subs_epu16
    pavgb _mm_avg_epu8 pavgw _mm_avg_epu16 psadbw _mm_sad_epu8 pmulhuw _mm_mulhi_epu16
    paddb _mm_add_epi8 paddw _mm_add_epi16 paddd _mm_add_epi32 paddq _mm_add_epi64
    psubb _mm_sub_epi8 psubw _mm_sub_epi16 psubd _mm_sub_epi32 psubq _mm_sub_epi64
    pand _mm_and_si128 pandn _mm_andnot_si128 por _mm_or_si128 pxor _mm_xor_si128
    pcmpeqb _mm_cmpeq_epi8 pcmpeqw _mm_cmpeq_epi16 pcmpeqd _mm_cmpeq_epi32
    pcmpgtb _mm_cmpgt_epi8 pcmpgtw _mm_cmpgt_epi16 pcmpgtd _mm_cmpgt_epi32
    punpcklbw _mm_unpacklo_epi8 punpcklwd _mm_unpacklo_epi16 punpckldq _mm_unpacklo_epi32 punpcklqdq _mm_unpacklo_epi64
    punpckhbw _mm_unpackhi_epi8 punpckhwd _mm_unpackhi_epi16 punpckhdq _mm_unpackhi_epi32 punpckhqdq _mm_unpackhi_epi64
    packsswb _mm_packs_epi16 packssdw _mm_packs_epi32 packuswb _mm_packus_epi16
    pmullw _mm_mullo_epi16 pmulhw _mm_mulhi_epi16 pmuludq _mm_mul_epu32 pmaddwd _mm_madd_epi16
    pmaxsw _mm_max_epi16 pminsw _mm_min_epi16 pmaxub _mm_max_epu8 pminub _mm_min_epu8
    psllw _mm_sll_epi16 pslld _mm_sll_epi32 psllq _mm_sll_epi64 psrlw _mm_srl_epi16 psrld _mm_srl_epi32 psrlq _mm_srl_epi64
    psraw _mm_sra_epi16 psrad _mm_sra_epi32
}

#[inline(always)] pub fn sqrtps(_: X, b: X) -> X { i!(_mm_sqrt_ps(b)) }
#[inline(always)] pub fn rsqrtps(_: X, b: X) -> X { i!(_mm_rsqrt_ps(b)) }
#[inline(always)] pub fn rcpps(_: X, b: X) -> X { i!(_mm_rcp_ps(b)) }
#[inline(always)] pub fn sqrtpd(_: X, b: X) -> X { dp(i!(_mm_sqrt_pd(pd(b)))) }
#[inline(always)] pub fn sqrtss(a: X, b: X) -> X { movss(a, i!(_mm_sqrt_ss(b))) }
#[inline(always)] pub fn rsqrtss(a: X, b: X) -> X { movss(a, i!(_mm_rsqrt_ss(b))) }
#[inline(always)] pub fn rcpss(a: X, b: X) -> X { movss(a, i!(_mm_rcp_ss(b))) }
#[inline(always)] pub fn sqrtsd(a: X, b: X) -> X { dp(i!(_mm_sqrt_sd(pd(a), pd(b)))) }

#[inline(always)] pub fn cvtss2sd(a: X, b: X) -> X { dp(i!(_mm_cvtss_sd(pd(a), b))) }
#[inline(always)] pub fn cvtsd2ss(a: X, b: X) -> X { i!(_mm_cvtsd_ss(a, pd(b))) }
#[inline(always)] pub fn cvtps2pd(_: X, b: X) -> X { dp(i!(_mm_cvtps_pd(b))) }
#[inline(always)] pub fn cvtpd2ps(_: X, b: X) -> X { i!(_mm_cvtpd_ps(pd(b))) }
#[inline(always)] pub fn cvtdq2ps(_: X, b: X) -> X { i!(_mm_cvtepi32_ps(si(b))) }
#[inline(always)] pub fn cvtdq2pd(_: X, b: X) -> X { dp(i!(_mm_cvtepi32_pd(si(b)))) }
#[inline(always)] pub fn cvtps2dq(_: X, b: X) -> X { is(i!(_mm_cvtps_epi32(b))) }
#[inline(always)] pub fn cvttps2dq(_: X, b: X) -> X { is(i!(_mm_cvttps_epi32(b))) }
#[inline(always)] pub fn cvtsi2ss(a: X, v: u32) -> X { i!(_mm_cvtsi32_ss(a, v as i32)) }
#[inline(always)] pub fn cvtsi2sd(a: X, v: u32) -> X { dp(i!(_mm_cvtsi32_sd(pd(a), v as i32))) }
#[inline(always)] pub fn cvttss2si(b: X) -> u32 { i!(_mm_cvttss_si32(b)) as u32 }
#[inline(always)] pub fn cvtss2si(b: X) -> u32 { i!(_mm_cvtss_si32(b)) as u32 }
#[inline(always)] pub fn cvttsd2si(b: X) -> u32 { i!(_mm_cvttsd_si32(pd(b))) as u32 }
#[inline(always)] pub fn cvtsd2si(b: X) -> u32 { i!(_mm_cvtsd_si32(pd(b))) as u32 }
/// Two packed integers from an MMX register or memory.
#[inline(always)] pub fn cvtpi2ps(a: X, v: X) -> X { is(i!(_mm_unpacklo_epi64(si(cvtdq2ps(a, movq(v))), _mm_srli_si128::<8>(si(a))))) }
#[inline(always)] pub fn cvtps2pi(b: X) -> X { cvtps2dq(b, movq(b)) }
#[inline(always)] pub fn cvttps2pi(b: X) -> X { cvttps2dq(b, movq(b)) }

#[inline(always)] pub fn movmskps(b: X) -> u32 { i!(_mm_movemask_ps(b)) as u32 }
#[inline(always)] pub fn movmskpd(b: X) -> u32 { i!(_mm_movemask_pd(pd(b))) as u32 }
#[inline(always)] pub fn pmovmskb(b: X) -> u32 { i!(_mm_movemask_epi8(si(b))) as u32 }

/// Replaces the low or high half (`movlps`, `movhps` and their double forms).
#[inline(always)] pub fn with_low64(a: X, v: u64) -> X { movsd(a, low64(v)) }
#[inline(always)] pub fn with_high64(a: X, v: u64) -> X { movlhps(a, low64(v)) }

#[inline(always)] pub fn shufps<const I: i32>(a: X, b: X) -> X { i!(_mm_shuffle_ps::<I>(a, b)) }
#[inline(always)] pub fn shufpd<const I: i32>(a: X, b: X) -> X { dp(i!(_mm_shuffle_pd::<I>(pd(a), pd(b)))) }
#[inline(always)] pub fn pshufd<const I: i32>(_: X, b: X) -> X { is(i!(_mm_shuffle_epi32::<I>(si(b)))) }
#[inline(always)] pub fn pshuflw<const I: i32>(_: X, b: X) -> X { is(i!(_mm_shufflelo_epi16::<I>(si(b)))) }
#[inline(always)] pub fn pshufhw<const I: i32>(_: X, b: X) -> X { is(i!(_mm_shufflehi_epi16::<I>(si(b)))) }
#[inline(always)] pub fn psrldq<const I: i32>(a: X) -> X { is(i!(_mm_srli_si128::<I>(si(a)))) }
#[inline(always)] pub fn pslldq<const I: i32>(a: X) -> X { is(i!(_mm_slli_si128::<I>(si(a)))) }

macro_rules! cmps { ($($n:ident $eq:ident $lt:ident $le:ident $un:ident $ne:ident $nlt:ident $nle:ident $ord:ident, $in:ident $out:ident);+) => {$(
    #[inline(always)] pub fn $n<const I: i32>(a: X, b: X) -> X {
        let (a, b) = ($in(a), $in(b));
        $out(i!(match I & 7 { 0 => $eq(a, b), 1 => $lt(a, b), 2 => $le(a, b), 3 => $un(a, b), 4 => $ne(a, b), 5 => $nlt(a, b), 6 => $nle(a, b), _ => $ord(a, b) }))
    }
)+}; }
#[inline(always)] fn id(x: X) -> X { x }
cmps! {
    cmpps _mm_cmpeq_ps _mm_cmplt_ps _mm_cmple_ps _mm_cmpunord_ps _mm_cmpneq_ps _mm_cmpnlt_ps _mm_cmpnle_ps _mm_cmpord_ps, id id;
    cmpss _mm_cmpeq_ss _mm_cmplt_ss _mm_cmple_ss _mm_cmpunord_ss _mm_cmpneq_ss _mm_cmpnlt_ss _mm_cmpnle_ss _mm_cmpord_ss, id id;
    cmppd _mm_cmpeq_pd _mm_cmplt_pd _mm_cmple_pd _mm_cmpunord_pd _mm_cmpneq_pd _mm_cmpnlt_pd _mm_cmpnle_pd _mm_cmpord_pd, pd dp;
    cmpsd _mm_cmpeq_sd _mm_cmplt_sd _mm_cmple_sd _mm_cmpunord_sd _mm_cmpneq_sd _mm_cmpnlt_sd _mm_cmpnle_sd _mm_cmpord_sd, pd dp
}

#[inline(always)] pub fn pextrw<const I: i32>(b: X) -> u32 { i!(_mm_extract_epi16::<I>(si(b))) as u32 & 0xffff }
#[inline(always)] pub fn pinsrw<const I: i32>(a: X, v: u32) -> X { is(i!(_mm_insert_epi16::<I>(si(a), v as i32))) }

/// (zf, pf, cf) as `comiss` and `fcomi` set them.
#[inline(always)] pub fn compare(a: f64, b: f64) -> (bool, bool, bool) {
    let un = a.is_nan() || b.is_nan();
    (a == b || un, un, a < b || un)
}
