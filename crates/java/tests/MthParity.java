import net.minecraft.util.Mth;

public class MthParity {
    public static void main(String[] args) {
        StringBuilder out = new StringBuilder();
        for (int i = 0; i < 65536; i++) {
            double radians = (i + 0.5) / 10430.378350470453;
            out.append("sin ").append(Double.doubleToRawLongBits(radians)).append('=').append(Float.floatToIntBits(Mth.sin(radians))).append('\n');
        }
        for (int i = 0; i < 65536; i += 7) {
            double radians = -(i + 0.25) / 10430.378350470453;
            out.append("sin ").append(Double.doubleToRawLongBits(radians)).append('=').append(Float.floatToIntBits(Mth.sin(radians))).append('\n');
            out.append("cos ").append(Double.doubleToRawLongBits(radians)).append('=').append(Float.floatToIntBits(Mth.cos(radians))).append('\n');
        }
        for (double radians : new double[]{-1.0, -1000.5, 1.0E12, Double.NaN, Double.POSITIVE_INFINITY, 0.0, -0.0, Math.PI / 2, Math.PI, -Math.PI / 2, 1.5 * Math.PI, (float) Math.PI}) {
            out.append("sin ").append(Double.doubleToRawLongBits(radians)).append('=').append(Float.floatToIntBits(Mth.sin(radians))).append('\n');
            out.append("cos ").append(Double.doubleToRawLongBits(radians)).append('=').append(Float.floatToIntBits(Mth.cos(radians))).append('\n');
        }
        System.out.print(out);
    }
}
