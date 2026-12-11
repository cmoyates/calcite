//! java.lang.Math.sin/cos as HotSpot computes them on aarch64: the StubRoutines::dsin/dcos stubs that
//! MacroAssembler::generate_dsin_dcos emits (src/hotspot/cpu/aarch64/macroAssembler_aarch64_trig.cpp and the tables in
//! stubRoutines_aarch64.cpp, openjdk/jdk25u tag jdk-25.0.5.1+2). The interpreter, C1 and C2 all call these stubs.
//!
//! They follow fdlibm (StrictMath) but not bit for bit, and every difference is kept here:
//! - fused multiply-adds (fmadd/fmsub/fnmsub, `mul_add` below) in the reduction and both kernels;
//! - the medium-range reduction checks npio2_hw for n <= 32 (fdlibm: n < 32);
//! - __kernel_rem_pio2 forms q[] with fused products, in a different order for the first terms and the recomputed ones;
//! - __kernel_cos takes |x| <= 0.3 as small (fdlibm: < 0.3), and after a reduction it still compares the high word of
//!   the original argument (register r3 is never reloaded), so a reduced argument always uses qx = 0.28125;
//! - NaN and infinite arguments return the NaN 0x7FF0000000000001.

const HALF: f64 = 0.5;
const INVPIO2: f64 = f64::from_bits(0x3FE4_5F30_6DC9_C883);
const PIO2_1: f64 = f64::from_bits(0x3FF9_21FB_5440_0000);
const PIO2_1T: f64 = f64::from_bits(0x3DD0_B461_1A62_6331);
const PIO2_2: f64 = f64::from_bits(0x3DD0_B461_1A60_0000);
const PIO2_2T: f64 = f64::from_bits(0x3BA3_198A_2E03_7073);
const PIO2_3: f64 = f64::from_bits(0x3BA3_198A_2E00_0000);
const PIO2_3T: f64 = f64::from_bits(0x397B_839A_2520_49C1);
const TWO24: f64 = f64::from_bits(0x4170_0000_0000_0000);
const TWON24: f64 = f64::from_bits(0x3E70_0000_0000_0000);
const STUB_NAN: f64 = f64::from_bits(0x7FF0_0000_0000_0001);

/// High words of n*pi/2 for n = 1..=32.
const NPIO2_HW: [u32; 32] = [
    0x3FF921FB, 0x400921FB, 0x4012D97C, 0x401921FB, 0x401F6A7A, 0x4022D97C, 0x4025FDBB, 0x402921FB, 0x402C463A, 0x402F6A7A,
    0x4031475C, 0x4032D97C, 0x40346B9C, 0x4035FDBB, 0x40378FDB, 0x403921FB, 0x403AB41B, 0x403C463A, 0x403DD85A, 0x403F6A7A,
    0x40407E4C, 0x4041475C, 0x4042106C, 0x4042D97C, 0x4043A28C, 0x40446B9C, 0x404534AC, 0x4045FDBB, 0x4046C6CB, 0x40478FDB,
    0x404858EB, 0x404921FB,
];

const S1: f64 = f64::from_bits(0xBFC5_5555_5555_5549);
const S2: f64 = f64::from_bits(0x3F81_1111_1110_F8A6);
const S3: f64 = f64::from_bits(0xBF2A_01A0_19C1_61D5);
const S4: f64 = f64::from_bits(0x3EC7_1DE3_57B1_FE7D);
const S5: f64 = f64::from_bits(0xBE5A_E5E6_8A2B_9CEB);
const S6: f64 = f64::from_bits(0x3DE5_D93A_5ACF_D57C);

const C1: f64 = f64::from_bits(0x3FA5_5555_5555_554C);
const C2: f64 = f64::from_bits(0xBF56_C16C_16C1_5177);
const C3: f64 = f64::from_bits(0x3EFA_01A0_19CB_1590);
const C4: f64 = f64::from_bits(0xBE92_7E4F_809C_52AD);
const C5: f64 = f64::from_bits(0x3E21_EE9E_BDB4_B1C4);
const C6: f64 = f64::from_bits(0xBDA8_FAE9_BE88_38D4);

/// 2/pi in 24-bit chunks (the stub keeps them as doubles).
const TWO_OVER_PI: [u32; 66] = [
    0xA2F983, 0x6E4E44, 0x1529FC, 0x2757D1, 0xF534DD, 0xC0DB62, 0x95993C, 0x439041, 0xFE5163, 0xABDEBB, 0xC561B7, 0x246E3A,
    0x424DD2, 0xE00649, 0x2EEA09, 0xD1921C, 0xFE1DEB, 0x1CB129, 0xA73EE8, 0x8235F5, 0x2EBB44, 0x84E99C, 0x7026B4, 0x5F7E41,
    0x3991D6, 0x398353, 0x39F49C, 0x845F8B, 0xBDF928, 0x3B1FF8, 0x97FFDE, 0x05980F, 0xEF2F11, 0x8B5A0A, 0x6D1F6D, 0x367ECF,
    0x27CB09, 0xB74F46, 0x3F669E, 0x5FEA2D, 0x7527BA, 0xC7EBE5, 0xF17B3D, 0x0739F7, 0x8A5292, 0xEA6BFB, 0x5FB11F, 0x8D5D08,
    0x560330, 0x46FC7B, 0x6BABF0, 0xCFBC20, 0x9AF436, 0x1DA9E3, 0x91615E, 0xE61B08, 0x659985, 0x5F14A0, 0x68408D, 0xFFD880,
    0x4D7327, 0x310606, 0x1556CA, 0x73A8C9, 0x60E27B, 0xC08C6B,
];

/// pi/2 in 24-bit chunks.
const PIO2: [f64; 8] = [
    f64::from_bits(0x3FF9_21FB_4000_0000),
    f64::from_bits(0x3E74_442D_0000_0000),
    f64::from_bits(0x3CF8_4698_8000_0000),
    f64::from_bits(0x3B78_CC51_6000_0000),
    f64::from_bits(0x39F0_1B83_8000_0000),
    f64::from_bits(0x387A_2520_4000_0000),
    f64::from_bits(0x36E3_8222_8000_0000),
    f64::from_bits(0x3569_F31D_0000_0000),
];

/// Highest index of the first q[] terms (jk = init_jk[prec = 2]).
const JK: usize = 4;

pub fn sin(x: f64) -> f64 {
    sin_or_cos(x, false)
}

pub fn cos(x: f64) -> f64 {
    sin_or_cos(x, true)
}

fn two_over_pi(index: usize) -> f64 {
    f64::from(TWO_OVER_PI[index])
}

/// FCVTZS to a 32-bit register: truncation, saturating, NaN to 0 (as Rust's `as i32`).
fn to_int(value: f64) -> i32 {
    value as i32
}

/// The biased-exponent bits of 2^exponent, as the stub builds them with a shift.
fn power_of_two(exponent: i32) -> f64 {
    f64::from_bits(u64::from((exponent + 1023) as u32) << 52)
}

fn sin_or_cos(x: f64, is_cos: bool) -> f64 {
    let bits = x.to_bits();
    let abs_bits = bits & 0x7FFF_FFFF_FFFF_FFFF;
    let ix = (abs_bits >> 32) as u32;
    if ix < 0x3E40_0000 {
        return if is_cos { 1.0 } else { x };
    }
    if ix <= 0x3FE9_21FB {
        return if is_cos { kernel_cos(x, 0.0, ix) } else { kernel_sin(x, None) };
    }
    if abs_bits >= 0x7FF0_0000_0000_0000 {
        return STUB_NAN;
    }
    let (n, y0, y1) = rem_pio2(x, bits, ix);
    let n = n as u32;
    let (use_sin, negate) = if is_cos {
        let swapped = n ^ (n >> 1);
        (n & 1 != 0, swapped & 1 != 0)
    } else {
        (n & 1 == 0, n & 2 != 0)
    };
    let value = if use_sin { kernel_sin(y0, Some(y1)) } else { kernel_cos(y0, y1, ix) };
    if negate { -value } else { value }
}

/// generate_kernel_sin; `tail` is y when iy is one.
fn kernel_sin(x: f64, tail: Option<f64>) -> f64 {
    let z = x * x;
    let v = z * x;
    let mut r = z.mul_add(S6, S5);
    r = z.mul_add(r, S4);
    r = z.mul_add(r, S3);
    r = z.mul_add(r, S2);
    match tail {
        None => v.mul_add(z.mul_add(r, S1), x),
        Some(y) => {
            let mut sum = HALF * y;
            sum = (-v).mul_add(r, sum);
            sum = (-z).mul_add(sum, y);
            sum = v.mul_add(S1, sum);
            x + sum
        }
    }
}

/// generate_kernel_cos; `ix` is register r3, the high word of the stub's |argument|.
fn kernel_cos(x: f64, y: f64, ix: u32) -> f64 {
    let z = x * x;
    let mut r = z.mul_add(C6, C5);
    r = z.mul_add(r, C4);
    let xy = x * y;
    r = z.mul_add(r, C3);
    r = z.mul_add(r, C2);
    let z_squared = z * z;
    r = z.mul_add(r, C1);
    if ix <= 0x3FD3_3333 {
        let sum = (-z_squared).mul_add(r, xy);
        return 1.0 - HALF.mul_add(z, sum);
    }
    let qx = if ix > 0x3FE9_0000 { 0.28125 } else { f64::from_bits(u64::from(ix.wrapping_sub(0x0020_0000)) << 32) };
    let correction = z_squared.mul_add(r, -xy);
    let h = HALF.mul_add(z, -qx);
    let a = 1.0 - qx;
    a - (h - correction)
}

fn exponent_field(value: f64) -> i64 {
    ((value.to_bits() << 1) >> 53) as i64
}

/// generate__ieee754_rem_pio2: n and the reduced argument y0 + y1, for |x| above pi/4.
fn rem_pio2(x: f64, bits: u64, ix: u32) -> (i32, f64, f64) {
    let signed_bits = bits as i64;
    if ix < 0x4002_D97C {
        let (n, sign) = if signed_bits < 0 { (-1, -1.0) } else { (1, 1.0) };
        let mut z = x - sign * PIO2_1;
        let tail = if ix == 0x3FF9_21FB {
            z -= sign * PIO2_2;
            PIO2_2T
        } else {
            PIO2_1T
        };
        let y0 = z - sign * tail;
        let y1 = (z - y0) - sign * tail;
        return (n, y0, y1);
    }
    if ix <= 0x4139_21FB {
        let t = x.abs();
        let scaled = t.mul_add(INVPIO2, HALF);
        let n = to_int(scaled);
        let fn_ = scaled.trunc();
        let mut r = (-fn_).mul_add(PIO2_1, t);
        let mut w = fn_ * PIO2_1T;
        let mut y0 = r - w;
        let checks_cancellation = n > 32 || ix == NPIO2_HW[(n - 1) as usize];
        if checks_cancellation {
            let j = i64::from(ix >> 20);
            if j - exponent_field(y0) > 16 {
                let t = r;
                let product = fn_ * PIO2_2;
                r = t - product;
                w = fn_.mul_add(PIO2_2T, product - (t - r));
                y0 = r - w;
                if j - exponent_field(y0) > 49 {
                    let t = r;
                    let product = fn_ * PIO2_3;
                    r = t - product;
                    w = fn_.mul_add(PIO2_3T, product - (t - r));
                    y0 = r - w;
                }
            }
        }
        let y1 = (r - y0) - w;
        return if signed_bits > 0 { (n, y0, y1) } else { (-n, -y0, -y1) };
    }
    let e0 = (ix >> 20) as i32 - 1046;
    let high = ix.wrapping_sub((e0 as u32) << 20);
    let mut z = f64::from_bits((u64::from(high) << 32) | (bits & 0xFFFF_FFFF));
    let x0 = z.trunc();
    let jv = (e0 - 3) / 24;
    z = (z - x0) * TWO24;
    let x1 = z.trunc();
    z -= x1;
    let jx = if z != 0.0 {
        2
    } else if x1 != 0.0 {
        1
    } else {
        0
    };
    let x2 = z * TWO24;
    let (n, y0, y1) = kernel_rem_pio2([x0, x1, x2], e0, jx, jv);
    if signed_bits >= 0 { (n, y0, y1) } else { (-n, -y0, -y1) }
}

/// generate__kernel_rem_pio2 for prec 2: n (unmasked) and y0 + y1 for a huge argument split into 24-bit pieces.
fn kernel_rem_pio2(x: [f64; 3], e0: i32, jx: usize, jv: i32) -> (i32, f64, f64) {
    let [x0, x1, x2] = x;
    let jv = jv.max(0);
    let mut q0 = e0 - 24 * (jv + 1);
    let jv = jv as usize;
    let mut f = [0.0f64; 20];
    for (index, slot) in f.iter_mut().enumerate().take(8) {
        let j = jv as i64 - jx as i64 + index as i64;
        *slot = if j < 0 { 0.0 } else { two_over_pi(j as usize) };
    }
    let mut q = [0.0f64; 20];
    for (i, slot) in q.iter_mut().enumerate().take(JK + 1) {
        *slot = match jx {
            0 => f[i] * x0,
            1 => f[i + 1].mul_add(x0, f[i] * x1),
            _ => f[i + 2].mul_add(x0, f[i + 1].mul_add(x1, f[i] * x2)),
        };
    }
    let power_of_q0 = power_of_two(q0);
    let power_of_minus_q0 = power_of_two(-q0);
    let mut iq = [0i32; 20];
    let mut jz = JK;
    let (n, mut z, ih) = loop {
        let mut z = q[jz];
        for (i, j) in (1..=jz).rev().enumerate() {
            let fw = (TWON24 * z).trunc();
            iq[i] = to_int((-TWO24).mul_add(fw, z));
            z = q[j - 1] + fw;
        }
        z *= power_of_q0;
        let floor = (z * 0.125).floor();
        z = (-floor).mul_add(8.0, z);
        let mut ih = 2;
        let whole = z.trunc();
        let mut n = to_int(z);
        z -= whole;
        if q0 < 0 {
            if z < 0.5 {
                ih = 0;
            }
        } else {
            let last = iq[jz - 1] as u32;
            if q0 == 0 {
                ih = (last >> 23) as i32;
            } else {
                let shift = (24 - q0) as u32;
                let carried = last >> shift;
                let kept = last.wrapping_sub(carried << shift);
                iq[jz - 1] = kept as i32;
                n = n.wrapping_add(carried as i32);
                ih = (kept >> (shift - 1)) as i32;
            }
        }
        if ih > 0 {
            n = n.wrapping_add(1);
            let mut carry = 0;
            for value in iq.iter_mut().take(jz) {
                let j = *value;
                if carry == 0 {
                    if j != 0 {
                        carry = 1;
                        *value = 0x0100_0000 - j;
                    }
                } else {
                    *value = 0x00FF_FFFF - j;
                }
            }
            if q0 > 0 {
                iq[jz - 1] &= 0x00FF_FFFF >> q0;
            }
            if ih == 2 {
                z = 1.0 - z;
                if carry != 0 {
                    z -= power_of_q0;
                }
            }
        }
        if z == 0.0 && iq[JK..jz].iter().fold(0, |bits, value| bits | value) == 0 {
            let terms = if iq[3] != 0 {
                1
            } else if iq[2] != 0 {
                2
            } else if iq[1] != 0 {
                3
            } else {
                4
            };
            for i in jz + 1..=jz + terms {
                f[jx + i] = two_over_pi(jv + i);
                let mut fw = x0 * f[jx + i];
                if jx >= 1 {
                    fw = x1.mul_add(f[jx + i - 1], fw);
                }
                if jx == 2 {
                    fw = x2.mul_add(f[jx + i - 2], fw);
                }
                q[i] = fw;
            }
            jz += terms;
            continue;
        }
        break (n, z, ih);
    };
    if z == 0.0 {
        loop {
            jz -= 1;
            q0 -= 24;
            if iq[jz] != 0 {
                break;
            }
        }
    } else {
        z *= power_of_minus_q0;
        if z >= TWO24 {
            let fw = (TWON24 * z).trunc();
            iq[jz] = to_int((-TWO24).mul_add(fw, z));
            q0 += 24;
            jz += 1;
            iq[jz] = to_int(fw);
        } else {
            iq[jz] = to_int(z);
        }
    }
    let mut fw = power_of_two(q0);
    for i in (0..=jz).rev() {
        q[i] = f64::from(iq[i]) * fw;
        fw *= TWON24;
    }
    let mut fq = [0.0f64; 20];
    for i in (0..=jz).rev() {
        let mut sum = 0.0f64;
        for (k, pio2) in PIO2.iter().enumerate().take((jz - i).min(JK) + 1) {
            sum = q[i + k].mul_add(*pio2, sum);
        }
        fq[jz - i] = sum;
    }
    let mut sum = 0.0f64;
    for value in fq[..=jz].iter().rev() {
        sum += value;
    }
    let mut tail = fq[0] - sum;
    for value in &fq[1..=jz] {
        tail += value;
    }
    if ih != 0 { (n, -sum, -tail) } else { (n, sum, tail) }
}
