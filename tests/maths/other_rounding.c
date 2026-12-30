/* SPDX-License-Identifier: GPL-3.0-or-later
 *
 * A maths library that rounds differently: every function gives what that of
 * the system gives, but for one unit in the last place. Loaded before a
 * program with LD_PRELOAD, it stands for any other machine. What still sounds
 * the same to the bit then does not depend on the library at all.
 *
 *     cc -O1 -shared -fPIC -o other_rounding.so other_rounding.c -ldl
 */
#define _GNU_SOURCE
#include <dlfcn.h>
#include <stdint.h>
#include <string.h>

/* Away from zero for some and towards it for others. Zeros, numbers without
 * end and those that are none stay, and so do small whole numbers and their
 * halves, which any library gets right. */
static double other(double x) {
  uint64_t bits;
  memcpy(&bits, &x, sizeof bits);
  uint64_t size = bits & 0x7fffffffffffffffu;
  if (size == 0 || size >= 0x7fe0000000000000u) return x;
  if (x > -1e6 && x < 1e6 && x * 2 == (double)(int64_t)(x * 2)) return x;
  bits += (bits >> 3 & 1) ? 1 : -1;
  memcpy(&x, &bits, sizeof x);
  return x;
}
static float otherf(float x) {
  uint32_t bits;
  memcpy(&bits, &x, sizeof bits);
  uint32_t size = bits & 0x7fffffffu;
  if (size == 0 || size >= 0x7f000000u) return x;
  if (x > -1e4f && x < 1e4f && x * 2 == (float)(int32_t)(x * 2)) return x;
  bits += (bits >> 3 & 1) ? 1 : -1;
  memcpy(&x, &bits, sizeof x);
  return x;
}
#define REAL(type, name)                                   \
  static type real;                                        \
  if (!real) real = (type)dlsym(RTLD_NEXT, name)
typedef double (*one)(double);
typedef float (*onef)(float);
typedef double (*two)(double, double);
typedef float (*twof)(float, float);
#define ONE(name)                                          \
  double name(double x) { REAL(one, #name); return other(real(x)); } \
  float name##f(float x) { REAL(onef, #name "f"); return otherf(real(x)); }
#define TWO(name)                                          \
  double name(double x, double y) { REAL(two, #name); return other(real(x, y)); } \
  float name##f(float x, float y) { REAL(twof, #name "f"); return otherf(real(x, y)); }

ONE(sin) ONE(cos) ONE(tan) ONE(asin) ONE(acos) ONE(atan)
ONE(sinh) ONE(cosh) ONE(tanh) ONE(asinh) ONE(acosh) ONE(atanh)
ONE(exp) ONE(exp2) ONE(exp10) ONE(expm1)
ONE(log) ONE(log2) ONE(log10) ONE(log1p) ONE(cbrt)
TWO(pow) TWO(atan2) TWO(hypot)

void sincos(double x, double *s, double *c) { *s = sin(x); *c = cos(x); }
void sincosf(float x, float *s, float *c) { *s = sinf(x); *c = cosf(x); }
