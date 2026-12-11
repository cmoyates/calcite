import java.io.BufferedWriter;
import java.io.IOException;
import java.io.OutputStreamWriter;
import java.util.SplittableRandom;
import java.util.function.DoubleBinaryOperator;
import java.util.function.DoubleUnaryOperator;

/// Prints `name <x bits> [<y bits>]=<result bits>` for java.lang.Math functions on the JDK the parity tests pin
/// (vanilla.toml jdk_release). Every line must match Calcite exactly: inputs mix uniform ranges, raw bit patterns over
/// the whole double range, values Minecraft feeds these functions (angles, floats widened to double) and special cases.
public class MathParity {
    private static final double[] SPECIAL = {
        0.0, -0.0, 1.0, -1.0, 0.5, -0.5, 2.0, -2.0, Double.MIN_VALUE, -Double.MIN_VALUE, Double.MIN_NORMAL, Double.MAX_VALUE,
        -Double.MAX_VALUE, Double.POSITIVE_INFINITY, Double.NEGATIVE_INFINITY, Double.NaN, Math.E, Math.PI, -Math.PI,
        Math.PI / 2, -Math.PI / 2, Math.PI / 4, 3 * Math.PI / 4, 1e-300, 1e300, 709.782712893384, -745.1332191019411,
        0.3, 0.78125, 1e-9, 4503599627370496.0, 9.223372036854776E18,
    };

    public static void main(String[] args) throws IOException {
        BufferedWriter out = new BufferedWriter(new OutputStreamWriter(System.out), 1 << 16);
        int count = Integer.parseInt(args[0]);
        String name = args[1];
        SplittableRandom random = new SplittableRandom(name.hashCode() * 31L + 12345L);
        DoubleBinaryOperator binary = switch (name) {
            case "pow" -> Math::pow;
            case "atan2" -> Math::atan2;
            case "hypot" -> Math::hypot;
            case "fmod" -> (a, b) -> a % b;
            default -> null;
        };
        if (binary != null) {
            for (double y : SPECIAL) {
                for (double x : SPECIAL) {
                    line(out, name, y, x, binary.applyAsDouble(y, x));
                }
            }
            for (int i = 0; i < count; i++) {
                double a = input(random, i, name);
                double b = name.equals("pow") ? exponent(random, i) : input(random, i / 7 + i % 7 * 13, name);
                line(out, name, a, b, binary.applyAsDouble(a, b));
            }
            out.flush();
            return;
        }
        DoubleUnaryOperator function = switch (name) {
            case "sin" -> Math::sin;
            case "cos" -> Math::cos;
            case "tan" -> Math::tan;
            case "asin" -> Math::asin;
            case "acos" -> Math::acos;
            case "atan" -> Math::atan;
            case "exp" -> Math::exp;
            case "log" -> Math::log;
            case "log10" -> Math::log10;
            case "sqrt" -> Math::sqrt;
            case "cbrt" -> Math::cbrt;
            case "sinh" -> Math::sinh;
            case "cosh" -> Math::cosh;
            case "tanh" -> Math::tanh;
            case "expm1" -> Math::expm1;
            case "log1p" -> Math::log1p;
            default -> throw new IllegalArgumentException("no Math function " + name);
        };
        for (double x : SPECIAL) {
            line(out, name, x, function.applyAsDouble(x));
        }
        for (int i = 0; i < count; i++) {
            double x = input(random, i, name);
            line(out, name, x, function.applyAsDouble(x));
        }
        out.flush();
    }

    private static double input(SplittableRandom random, int i, String name) {
        return switch (i % 8) {
            case 0 -> random.nextDouble();
            case 1 -> (random.nextDouble() - 0.5) * 4.0 * Math.PI;
            case 2 -> (random.nextDouble() - 0.5) * 2000.0;
            case 3 -> (double) ((float) (random.nextFloat() * (float) Math.PI) * (random.nextBoolean() ? 1 : -1));
            case 4 -> Double.longBitsToDouble(random.nextLong());
            case 5 -> Double.longBitsToDouble(random.nextLong(0x3c00000000000000L, 0x4400000000000000L)) * (random.nextBoolean() ? 1 : -1);
            case 6 -> (random.nextDouble() - 0.5) * 2e6;
            default -> random.nextInt(-4096, 4096) / 16.0 + (random.nextBoolean() ? 0.0 : Math.ulp(1.0) * random.nextInt(-8, 8));
        };
    }

    private static double exponent(SplittableRandom random, int i) {
        return switch (i % 6) {
            case 0 -> 1.3333333333333333;
            case 1 -> 0.6666666666666666;
            case 2 -> random.nextInt(-12, 13);
            case 3 -> random.nextInt(-40, 41) / 4.0;
            case 4 -> (random.nextDouble() - 0.5) * 60.0;
            default -> Double.longBitsToDouble(random.nextLong());
        };
    }

    private static void line(BufferedWriter out, String name, double x, double result) throws IOException {
        out.write(name + " " + Double.doubleToRawLongBits(x) + "=" + Double.doubleToRawLongBits(result));
        out.newLine();
    }

    private static void line(BufferedWriter out, String name, double a, double b, double result) throws IOException {
        out.write(name + " " + Double.doubleToRawLongBits(a) + " " + Double.doubleToRawLongBits(b) + "=" + Double.doubleToRawLongBits(result));
        out.newLine();
    }
}
