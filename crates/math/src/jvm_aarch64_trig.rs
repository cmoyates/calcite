//! java.lang.Math.sin and cos with the results the pinned JVM gives on aarch64. Derived from fdlibm 5.3
//! (https://www.netlib.org/fdlibm/, Sun Microsystems, see NOTICE): k_sin.c, k_cos.c, e_rem_pio2.c and k_rem_pio2.c
//! (prec = 2), with s_sin.c/s_cos.c's dispatch.
//!
//! On aarch64 the JVM's Math.sin/cos are not StrictMath's (fdlibm's) results bit for bit. Measured against the JVM,
//! these modifications reproduce it exactly:
//! - the kernels and the medium and large reductions use fused multiply-adds (`mul_add`) at the steps marked below;
//! - the medium reduction tries the extra-precision iterations when n == npio2 entry for n <= 32 (fdlibm: n < 32);
//! - the cos kernel treats |x| <= 0.3 as small (fdlibm: < 0.3), and after a reduction it compares the high word of
//!   the original argument instead of the reduced one, so a reduced argument always uses qx = 0.28125;
//! - NaN and infinite arguments give the NaN with bits 0x7FF0000000000001.

#![allow(clippy::excessive_precision)]

use crate::fdlibm::scalbn;

/// Measured JVM result for a NaN or infinite argument.
const NON_FINITE_RESULT: f64 = f64::from_bits(0x7ff0_0000_0000_0001);

const S1: f64 = f64::from_bits(0xbfc5_5555_5555_5549);
const S2: f64 = f64::from_bits(0x3f81_1111_1110_f8a6);
const S3: f64 = f64::from_bits(0xbf2a_01a0_19c1_61d5);
const S4: f64 = f64::from_bits(0x3ec7_1de3_57b1_fe7d);
const S5: f64 = f64::from_bits(0xbe5a_e5e6_8a2b_9ceb);
const S6: f64 = f64::from_bits(0x3de5_d93a_5acf_d57c);

const C1: f64 = f64::from_bits(0x3fa5_5555_5555_554c);
const C2: f64 = f64::from_bits(0xbf56_c16c_16c1_5177);
const C3: f64 = f64::from_bits(0x3efa_01a0_19cb_1590);
const C4: f64 = f64::from_bits(0xbe92_7e4f_809c_52ad);
const C5: f64 = f64::from_bits(0x3e21_ee9e_bdb4_b1c4);
const C6: f64 = f64::from_bits(0xbda8_fae9_be88_38d4);

const INVPIO2: f64 = f64::from_bits(0x3fe4_5f30_6dc9_c883);
const PIO2_1: f64 = f64::from_bits(0x3ff9_21fb_5440_0000);
const PIO2_1T: f64 = f64::from_bits(0x3dd0_b461_1a62_6331);
const PIO2_2: f64 = f64::from_bits(0x3dd0_b461_1a60_0000);
const PIO2_2T: f64 = f64::from_bits(0x3ba3_198a_2e03_7073);
const PIO2_3: f64 = f64::from_bits(0x3ba3_198a_2e00_0000);
const PIO2_3T: f64 = f64::from_bits(0x397b_839a_2520_49c1);

const TWO24: f64 = 1.67772160000000000000e+07;
const TWON24: f64 = 5.96046447753906250000e-08;

/// High words of n*pi/2 for n = 1..=32.
const NPIO2_HW: [i32; 32] = [
    0x3FF921FB, 0x400921FB, 0x4012D97C, 0x401921FB, 0x401F6A7A, 0x4022D97C, 0x4025FDBB, 0x402921FB, 0x402C463A,
    0x402F6A7A, 0x4031475C, 0x4032D97C, 0x40346B9C, 0x4035FDBB, 0x40378FDB, 0x403921FB, 0x403AB41B, 0x403C463A,
    0x403DD85A, 0x403F6A7A, 0x40407E4C, 0x4041475C, 0x4042106C, 0x4042D97C, 0x4043A28C, 0x40446B9C, 0x404534AC,
    0x4045FDBB, 0x4046C6CB, 0x40478FDB, 0x404858EB, 0x404921FB,
];

/// 2/pi in 24-bit chunks.
const TWO_OVER_PI: [i32; 66] = [
    0xA2F983, 0x6E4E44, 0x1529FC, 0x2757D1, 0xF534DD, 0xC0DB62, 0x95993C, 0x439041, 0xFE5163, 0xABDEBB, 0xC561B7,
    0x246E3A, 0x424DD2, 0xE00649, 0x2EEA09, 0xD1921C, 0xFE1DEB, 0x1CB129, 0xA73EE8, 0x8235F5, 0x2EBB44, 0x84E99C,
    0x7026B4, 0x5F7E41, 0x3991D6, 0x398353, 0x39F49C, 0x845F8B, 0xBDF928, 0x3B1FF8, 0x97FFDE, 0x05980F, 0xEF2F11,
    0x8B5A0A, 0x6D1F6D, 0x367ECF, 0x27CB09, 0xB74F46, 0x3F669E, 0x5FEA2D, 0x7527BA, 0xC7EBE5, 0xF17B3D, 0x0739F7,
    0x8A5292, 0xEA6BFB, 0x5FB11F, 0x8D5D08, 0x560330, 0x46FC7B, 0x6BABF0, 0xCFBC20, 0x9AF436, 0x1DA9E3, 0x91615E,
    0xE61B08, 0x659985, 0x5F14A0, 0x68408D, 0xFFD880, 0x4D7327, 0x310606, 0x1556CA, 0x73A8C9, 0x60E27B, 0xC08C6B,
];

/// pi/2 in 24-bit chunks.
const PIO2: [f64; 8] = [
    f64::from_bits(0x3ff9_21fb_4000_0000),
    f64::from_bits(0x3e74_442d_0000_0000),
    f64::from_bits(0x3cf8_4698_8000_0000),
    f64::from_bits(0x3b78_cc51_6000_0000),
    f64::from_bits(0x39f0_1b83_8000_0000),
    f64::from_bits(0x387a_2520_4000_0000),
    f64::from_bits(0x36e3_8222_8000_0000),
    f64::from_bits(0x3569_f31d_0000_0000),
];

/// jk = jp = init_jk[prec = 2]: highest index of the first q[] terms and of the PIo2 terms used.
const JK: usize = 4;

fn high(x: f64) -> i32 {
    (x.to_bits() >> 32) as i32
}

fn low(x: f64) -> u32 {
    x.to_bits() as u32
}

fn from_words(high: i32, low: u32) -> f64 {
    f64::from_bits((u64::from(high as u32) << 32) | u64::from(low))
}

pub fn sin(x: f64) -> f64 {
    sin_or_cos(x, false)
}

pub fn cos(x: f64) -> f64 {
    sin_or_cos(x, true)
}

fn sin_or_cos(x: f64, is_cos: bool) -> f64 {
    let ix = high(x) & 0x7fffffff;
    if ix < 0x3e400000 {
        return if is_cos { 1.0 } else { x };
    }
    if ix <= 0x3fe921fb {
        return if is_cos { kernel_cos(x, 0.0, ix) } else { kernel_sin(x, None) };
    }
    if ix >= 0x7ff00000 {
        return NON_FINITE_RESULT;
    }
    let (n, y0, y1) = rem_pio2(x, ix);
    // sin: n&3 -> sin, cos, -sin, -cos; cos is the same table shifted by one quadrant.
    // The cos kernel gets the original argument's high word (measured JVM behaviour, see the module doc).
    match n.wrapping_add(i32::from(is_cos)) & 3 {
        0 => kernel_sin(y0, Some(y1)),
        1 => kernel_cos(y0, y1, ix),
        2 => -kernel_sin(y0, Some(y1)),
        _ => -kernel_cos(y0, y1, ix),
    }
}

/// k_sin.c on [-pi/4, pi/4], `tail` the low part of a reduced argument. Measured JVM evaluation: the polynomial in
/// fused steps, and the combination with the tail in fused steps.
fn kernel_sin(x: f64, tail: Option<f64>) -> f64 {
    let z = x * x;
    let v = z * x;
    let r = z.mul_add(z.mul_add(z.mul_add(z.mul_add(S6, S5), S4), S3), S2);
    match tail {
        None => v.mul_add(z.mul_add(r, S1), x),
        Some(y) => {
            let mut t = 0.5 * y;
            t = (-v).mul_add(r, t);
            t = (-z).mul_add(t, y);
            t = v.mul_add(S1, t);
            x + t
        }
    }
}

/// k_cos.c on [-pi/4, pi/4] with tail `y`. `ix` is the high word of |x| for the small-argument and qx tests: after a
/// reduction the JVM passes the original argument's (measured), so those tests then always take the qx = 0.28125
/// path. Fused steps as measured on the JVM; |x| <= 0.3 inclusive counts as small.
fn kernel_cos(x: f64, y: f64, ix: i32) -> f64 {
    let z = x * x;
    let r = z.mul_add(z.mul_add(z.mul_add(z.mul_add(z.mul_add(C6, C5), C4), C3), C2), C1);
    let xy = x * y;
    let zz = z * z;
    if ix <= 0x3FD33333 {
        return 1.0 - 0.5f64.mul_add(z, (-zz).mul_add(r, xy));
    }
    let qx = if ix > 0x3fe90000 { 0.28125 } else { from_words(ix - 0x00200000, 0) };
    (1.0 - qx) - (0.5f64.mul_add(z, -qx) - zz.mul_add(r, -xy))
}

/// e_rem_pio2.c: x = n*pi/2 + (y0 + y1), |y0 + y1| <= pi/4. `ix` is the high word of |x| > pi/4, finite.
fn rem_pio2(x: f64, ix: i32) -> (i32, f64, f64) {
    let hx = high(x);
    if ix < 0x4002d97c {
        // |x| < 3pi/4: fdlibm's n = +-1 case exactly
        return if hx > 0 {
            let mut z = x - PIO2_1;
            if ix != 0x3ff921fb {
                let y0 = z - PIO2_1T;
                (1, y0, (z - y0) - PIO2_1T)
            } else {
                z -= PIO2_2;
                let y0 = z - PIO2_2T;
                (1, y0, (z - y0) - PIO2_2T)
            }
        } else {
            let mut z = x + PIO2_1;
            if ix != 0x3ff921fb {
                let y0 = z + PIO2_1T;
                (-1, y0, (z - y0) + PIO2_1T)
            } else {
                z += PIO2_2;
                let y0 = z + PIO2_2T;
                (-1, y0, (z - y0) + PIO2_2T)
            }
        };
    }
    if ix <= 0x413921fb {
        // medium: |x| <~ 2^19 * pi/2
        let t = x.abs();
        let fn_ = t.mul_add(INVPIO2, 0.5).trunc();
        let n = fn_ as i32;
        let mut r = (-fn_).mul_add(PIO2_1, t);
        let mut w = fn_ * PIO2_1T;
        let mut y0 = r - w;
        if n > 32 || ix == NPIO2_HW[(n - 1) as usize] {
            let j = ix >> 20;
            if j - ((high(y0) >> 20) & 0x7ff) > 16 {
                let t = r;
                let w2 = fn_ * PIO2_2;
                r = t - w2;
                w = fn_.mul_add(PIO2_2T, w2 - (t - r));
                y0 = r - w;
                if j - ((high(y0) >> 20) & 0x7ff) > 49 {
                    let t = r;
                    let w3 = fn_ * PIO2_3;
                    r = t - w3;
                    w = fn_.mul_add(PIO2_3T, w3 - (t - r));
                    y0 = r - w;
                }
            }
        }
        let y1 = (r - y0) - w;
        return if hx < 0 { (-n, -y0, -y1) } else { (n, y0, y1) };
    }
    // large: z = scalbn(|x|, ilogb(x) - 23), split into 24-bit chunks
    let e0 = (ix >> 20) - 1046;
    let mut z = from_words(ix - (e0 << 20), low(x));
    let mut tx = [0.0; 3];
    for chunk in tx.iter_mut().take(2) {
        *chunk = f64::from(z as i32);
        z = (z - *chunk) * TWO24;
    }
    tx[2] = z;
    let mut nx = 3;
    while tx[nx - 1] == 0.0 {
        nx -= 1;
    }
    let (n, y0, y1) = kernel_rem_pio2(&tx[..nx], e0);
    if hx < 0 { (n.wrapping_neg(), -y0, -y1) } else { (n, y0, y1) }
}

/// k_rem_pio2.c with prec = 2. The products forming q[] and fq[] are fused as measured on the JVM; n is returned
/// unmasked (only its low bits are used).
fn kernel_rem_pio2(x: &[f64], e0: i32) -> (i32, f64, f64) {
    let jx = x.len() - 1;
    let jv = ((e0 - 3) / 24).max(0);
    let mut q0 = e0 - 24 * (jv + 1);

    let mut f = [0.0; 20];
    let mut j = jv - jx as i32;
    for slot in f.iter_mut().take(jx + JK + 1) {
        *slot = if j < 0 { 0.0 } else { f64::from(TWO_OVER_PI[j as usize]) };
        j += 1;
    }

    let mut q = [0.0; 20];
    for i in 0..=JK {
        q[i] = match jx {
            0 => f[i] * x[0],
            1 => f[i + 1].mul_add(x[0], f[i] * x[1]),
            _ => f[i + 2].mul_add(x[0], f[i + 1].mul_add(x[1], f[i] * x[2])),
        };
    }

    let mut jz = JK;
    let mut iq = [0i32; 20];
    let (mut n, mut ih, mut z);
    loop {
        // distill q[] into iq[] reversingly
        z = q[jz];
        let mut i = 0;
        let mut j = jz;
        while j > 0 {
            let fw = f64::from((TWON24 * z) as i32);
            iq[i] = (z - TWO24 * fw) as i32;
            z = q[j - 1] + fw;
            i += 1;
            j -= 1;
        }

        z = scalbn(z, q0);
        z -= 8.0 * (z * 0.125).floor();
        n = z as i32;
        z -= f64::from(n);
        ih = 0;
        if q0 > 0 {
            let i = iq[jz - 1] >> (24 - q0);
            n += i;
            iq[jz - 1] -= i << (24 - q0);
            ih = iq[jz - 1] >> (23 - q0);
        } else if q0 == 0 {
            ih = iq[jz - 1] >> 23;
        } else if z >= 0.5 {
            ih = 2;
        }

        if ih > 0 {
            n += 1;
            let mut carry = 0;
            for digit in iq.iter_mut().take(jz) {
                let j = *digit;
                if carry == 0 {
                    if j != 0 {
                        carry = 1;
                        *digit = 0x1000000 - j;
                    }
                } else {
                    *digit = 0xffffff - j;
                }
            }
            match q0 {
                1 => iq[jz - 1] &= 0x7fffff,
                2 => iq[jz - 1] &= 0x3fffff,
                _ => {}
            }
            if ih == 2 {
                z = 1.0 - z;
                if carry != 0 {
                    z -= scalbn(1.0, q0);
                }
            }
        }

        if z == 0.0 && iq[JK..jz].iter().fold(0, |acc, &digit| acc | digit) == 0 {
            // need recomputation: k more terms
            let mut k = 1;
            while iq[JK - k] == 0 {
                k += 1;
            }
            for i in jz + 1..=jz + k {
                f[jx + i] = f64::from(TWO_OVER_PI[jv as usize + i]);
                let mut fw = x[0] * f[jx + i];
                if jx >= 1 {
                    fw = x[1].mul_add(f[jx + i - 1], fw);
                }
                if jx >= 2 {
                    fw = x[2].mul_add(f[jx + i - 2], fw);
                }
                q[i] = fw;
            }
            jz += k;
            continue;
        }
        break;
    }

    // chop off zero terms
    if z == 0.0 {
        jz -= 1;
        q0 -= 24;
        while iq[jz] == 0 {
            jz -= 1;
            q0 -= 24;
        }
    } else {
        z = scalbn(z, -q0);
        if z >= TWO24 {
            let fw = f64::from((TWON24 * z) as i32);
            iq[jz] = (z - TWO24 * fw) as i32;
            jz += 1;
            q0 += 24;
            iq[jz] = fw as i32;
        } else {
            iq[jz] = z as i32;
        }
    }

    // integer chunks to floating point
    let mut fw = scalbn(1.0, q0);
    for i in (0..=jz).rev() {
        q[i] = fw * f64::from(iq[i]);
        fw *= TWON24;
    }

    // fq[jz-i] = sum PIo2[k] * q[i+k], fused
    let mut fq = [0.0; 20];
    for i in (0..=jz).rev() {
        let mut fw = 0.0;
        for k in 0..=JK.min(jz - i) {
            fw = q[i + k].mul_add(PIO2[k], fw);
        }
        fq[jz - i] = fw;
    }

    // compress fq[] into y0, y1
    let mut fw = 0.0;
    for &term in fq[..=jz].iter().rev() {
        fw += term;
    }
    let y0 = if ih == 0 { fw } else { -fw };
    let mut fw = fq[0] - fw;
    for &term in &fq[1..=jz] {
        fw += term;
    }
    let y1 = if ih == 0 { fw } else { -fw };
    (n, y0, y1)
}
