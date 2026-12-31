/* The compiler calls these functions for conversions of half, but macOS does not export them. For macOS
 * it passes a half as an integer. */
#include <stdint.h>
#define HIDDEN __attribute__((visibility("hidden")))

HIDDEN float __extendhfsf2(uint16_t half) {
	uint32_t sign = (uint32_t)(half & 0x8000) << 16, rest = half & 0x7fff, bits;
	if (rest < 0x400)
		bits = __builtin_bit_cast(uint32_t, (float)rest * 0x1p-24f);
	else if (rest < 0x7c00)
		bits = (rest << 13) + ((127 - 15) << 23);
	else
		bits = 0x7f800000 | rest << 13 | (rest > 0x7c00 ? 0x400000 : 0);
	return __builtin_bit_cast(float, sign | bits);
}

HIDDEN uint16_t __truncdfhf2(double value) {
	uint64_t bits = __builtin_bit_cast(uint64_t, value), rest = bits & ~0ull >> 1;
	double positive = __builtin_bit_cast(double, rest);
	uint16_t sign = bits >> 48 & 0x8000, half;
	if (positive != positive) {
		half = 0x7e00 | (rest >> 42 & 0x1ff);
	} else if (positive >= 65520.0) {
		half = 0x7c00;
	} else if (positive < 0x1p-14) {
		half = __builtin_bit_cast(uint64_t, positive + 0x1p28); /* the last bit of the sum is 2^-24 */
	} else {
		uint64_t rebased = rest - ((uint64_t)(1023 - 15) << 52), lost = rebased << 22, middle = 1ull << 63;
		half = rebased >> 42;
		half += lost > middle || (lost == middle && (half & 1));
	}
	return sign | half;
}

HIDDEN uint16_t __truncsfhf2(float value) {
	return __truncdfhf2(value);
}
