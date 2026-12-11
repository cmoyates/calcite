//! java.lang.Math with the results vanilla gets on the JDK the parity tests pin (vanilla.toml jdk_release, HotSpot on
//! aarch64): sin and cos are fdlibm-derived with the JVM's measured aarch64 evaluation (jvm_aarch64_trig), atan, exp,
//! log, pow, etc. are ports of fdlibm 5.3 (fdlibm), whose results StrictMath is specified to return and which the
//! JVM's aarch64 Math matches.

mod jvm_aarch64_trig;
mod fdlibm;

pub use jvm_aarch64_trig::{cos, sin};

pub fn tan(x: f64) -> f64 {
    libm::tan(x)
}

pub fn asin(x: f64) -> f64 {
    libm::asin(x)
}

pub fn acos(x: f64) -> f64 {
    libm::acos(x)
}

pub fn atan(x: f64) -> f64 {
    fdlibm::atan(x)
}

pub fn atan2(y: f64, x: f64) -> f64 {
    fdlibm::atan2(y, x)
}

pub fn exp(x: f64) -> f64 {
    fdlibm::exp(x)
}

pub fn log(x: f64) -> f64 {
    fdlibm::log(x)
}

pub fn log10(x: f64) -> f64 {
    fdlibm::log10(x)
}

pub fn pow(x: f64, y: f64) -> f64 {
    fdlibm::pow(x, y)
}

pub fn sqrt(x: f64) -> f64 {
    x.sqrt()
}

pub fn cbrt(x: f64) -> f64 {
    fdlibm::cbrt(x)
}

pub fn sinh(x: f64) -> f64 {
    fdlibm::sinh(x)
}

pub fn cosh(x: f64) -> f64 {
    fdlibm::cosh(x)
}

pub fn tanh(x: f64) -> f64 {
    fdlibm::tanh(x)
}

pub fn expm1(x: f64) -> f64 {
    fdlibm::expm1(x)
}

pub fn log1p(x: f64) -> f64 {
    fdlibm::log1p(x)
}

pub fn hypot(x: f64, y: f64) -> f64 {
    fdlibm::hypot(x, y)
}

/// Java's double `%`: the exact remainder, as Rust's `%` computes it, except that x86_64 HotSpot (measured, in every
/// execution mode) answers an invalid remainder (`x % 0`, `inf % y`) with the x86 default NaN, sign bit set, where
/// Rust's fmod gives a positive NaN.
pub fn remainder(dividend: f64, divisor: f64) -> f64 {
    let remainder = dividend % divisor;
    if cfg!(target_arch = "x86_64") && remainder.is_nan() && !dividend.is_nan() && !divisor.is_nan() {
        return f64::from_bits(X86_DEFAULT_NAN);
    }
    remainder
}

/// The NaN x86 SSE arithmetic produces for an invalid operation (0 * inf, inf - inf, 0 / 0): negative, quiet.
const X86_DEFAULT_NAN: u64 = 0xfff8_0000_0000_0000;

pub fn min_f32(a: f32, b: f32) -> f32 {
    if a.is_nan() {
        return a;
    }
    if a == 0.0 && b == 0.0 && b.is_sign_negative() {
        return b;
    }
    if a <= b { a } else { b }
}

pub fn max_f32(a: f32, b: f32) -> f32 {
    if a.is_nan() {
        return a;
    }
    if a == 0.0 && b == 0.0 && a.is_sign_negative() {
        return b;
    }
    if a >= b { a } else { b }
}

pub fn clamp_f32(value: f32, min: f32, max: f32) -> f32 {
    min_f32(max, max_f32(value, min))
}

pub fn max_f64(a: f64, b: f64) -> f64 {
    if a.is_nan() {
        return a;
    }
    if a == 0.0 && b == 0.0 && a.is_sign_negative() {
        return b;
    }
    if a >= b { a } else { b }
}

pub fn cos_from_sin(sin: f32, angle: f32) -> f32 {
    let cos = (1.0 - sin * sin).sqrt();
    let a = angle + std::f32::consts::FRAC_PI_2;
    let mut b = a - ((a / std::f32::consts::TAU) as i32) as f32 * std::f32::consts::TAU;
    if b < 0.0 {
        b += std::f32::consts::TAU;
    }
    if b >= std::f32::consts::PI { -cos } else { cos }
}

pub fn rotate_y([x, y, z]: [f32; 3], angle: f32) -> [f32; 3] {
    let sin = sin(f64::from(angle)) as f32;
    let cos = cos_from_sin(sin, angle);
    [x * cos + z * sin, y, -x * sin + z * cos]
}
