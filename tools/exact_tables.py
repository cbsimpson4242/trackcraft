"""Works out the tables of desktop/src/audio/exact/tables.rs.

    python3 tools/exact_tables.py > desktop/src/audio/exact/tables.rs

Only whole numbers and decimal arithmetic with 80 digits are used, so any
machine writes the same file. The numbers never change by themselves: a table
that differs changes how every project sounds.
"""
# SPDX-License-Identifier: GPL-3.0-or-later
from decimal import Decimal as D, getcontext
from fractions import Fraction

getcontext().prec = 80
LN2 = D(2).ln()


def arctan_of(n):
    """atan(1/n)"""
    total, term, k = D(0), D(1) / n, 0
    while abs(term) > D(10) ** -90:
        total += (term if k % 2 == 0 else -term) / (2 * k + 1)
        term /= n * n
        k += 1
    return total


PI = 4 * (4 * arctan_of(5) - arctan_of(239))


def nearest(x):
    """The nearest double, as its shortest decimal."""
    return float(Fraction(x))


def short(x, bits):
    """x to a whole number of 2^-bits."""
    return Fraction(round(Fraction(x) * 2 ** bits), 2 ** bits)


def series(start, factor):
    """Sum of start * factor(1) * factor(2) ..."""
    total, term, k = D(0), D(start), 1
    while abs(term) > D(10) ** -90:
        total += term
        term *= factor(k)
        k += 1
    return total


# What is left of each function once its first terms are taken off, by z = x*x.
def sine(z):
    return series(D(-1) / 6, lambda k: -z / ((2 * k + 2) * (2 * k + 3)))


def cosine(z):
    return series(D(1) / 24, lambda k: -z / ((2 * k + 3) * (2 * k + 4)))


def arctan(z):
    total, power, k = D(0), D(1), 0
    while abs(power) > D(10) ** -90:
        total += (power if k % 2 else -power) / (2 * k + 3)
        power *= z
        k += 1
    return total


def tanh(x):
    return ((2 * x).exp() - 1) / ((2 * x).exp() + 1)


def fit(f, top, count, low=0):
    """Coefficients of the polynomial through f at Chebyshev's points in low..top."""
    at = [D(low) + (D(top) - D(low)) *
          (1 + series(1, lambda k, a=PI * (2 * i + 1) / (2 * count): -a * a / ((2 * k - 1) * 2 * k))) / 2
          for i in range(count)]
    # Divided differences, then multiplied out.
    d = [f(x) for x in at]
    for j in range(1, count):
        for i in range(count - 1, j - 1, -1):
            d[i] = (d[i] - d[i - 1]) / (at[i] - at[i - j])
    out = [D(0)] * count
    for i in range(count - 1, -1, -1):
        for j in range(count - 1, 0, -1):
            out[j] = out[j - 1] - at[i] * out[j]
        out[0] = d[i] - at[i] * out[0]
    return [nearest(c) for c in out]


def one(name, value, about):
    print(f'/// {about}\npub const {name}: f64 = {value!r};')


def pair(name, value, about, bits=None):
    high = Fraction(nearest(value)) if bits is None else short(value, bits)
    one(name + '_HIGH', float(high), about)
    one(name + '_LOW', nearest(Fraction(value) - high), 'What the one above lacks.')


def table(name, rows, about):
    width = len(rows[0])
    kind = 'f64' if width == 1 else f'[f64; {width}]'
    print(f'/// {about}\n#[rustfmt::skip]\npub static {name}: [{kind}; {len(rows)}] = [')
    for row in rows:
        text = ', '.join(repr(v) for v in row)
        print(f'    {text},' if width == 1 else f'    [{text}],')
    print('];')


def main():
    print('// SPDX-License-Identifier: GPL-3.0-or-later')
    print('//! Written by tools/exact_tables.py. Do not edit.')
    pair('LN2', LN2, 'Logarithm of two. Eleven bits times it are exact.', 42)
    pair('PER_LN2', 1 / LN2, 'One over the logarithm of two.')
    pair('PER_LN10', 1 / D(10).ln(), 'One over the logarithm of ten.')
    one('STEPS_PER_E', nearest(128 / LN2), 'Steps of `POWERS` for each whole exponent of e.')
    high = short(LN2 / 128, 42)
    one('STEP_HIGH', float(high), 'One of those steps. Eighteen bits times it are exact.')
    one('STEP_LOW', nearest(Fraction(LN2 / 128) - high), 'What the one above lacks.')
    pair('HALF_PI', PI / 2, 'Half a turn of a half circle.')
    # Three parts of 33 bits: twenty bits times each are exact.
    left, parts = Fraction(PI / 2), []
    for bits in (32, 65, 98):
        parts.append(short(left, bits))
        left -= parts[-1]
    table('HALF_PIS', [[float(p)] for p in parts] + [[nearest(left)]], 'The same in parts, the first three short.')
    one('PER_HALF_PI', nearest(2 / PI), 'One over it.')
    table('SINE', [[c] for c in fit(sine, (PI / 4 + D('0.001')) ** 2, 7)], 'sin x = x + x^3 (these by x^2).')
    table('COSINE', [[c] for c in fit(cosine, (PI / 4 + D('0.001')) ** 2, 7)], 'cos x = 1 - x^2 / 2 + x^4 (these by x^2).')
    table('SINE_SHORT', [[c] for c in fit(sine, (PI / 4 + D('0.001')) ** 2, 5)], 'The same for results in single precision.')
    table('COSINE_SHORT', [[c] for c in fit(cosine, (PI / 4 + D('0.001')) ** 2, 5)], 'The same for results in single precision.')
    table('ARCTAN', [[c] for c in fit(arctan, D('0.1916'), 12)], 'atan x = x + x^3 (these by x^2), up to 7/16.')
    corners = []
    for x in (D('0.5'), D(1), D('1.5')):
        # By way of the angle that is left beside a quarter turn's half.
        y = (x - 1) / (x + 1)
        value = PI / 4 + y * (1 + y * y * arctan(y * y))
        corners.append([nearest(value), nearest(Fraction(value) - Fraction(nearest(value)))])
    corners.append([nearest(PI / 2), nearest(Fraction(PI / 2) - Fraction(nearest(PI / 2)))])
    table('CORNERS', corners, 'Angles whose tangents are 1/2, 1, 3/2 and without end.')
    rows = []
    for i in range(128):
        value = (LN2 * i / 128).exp()
        high = nearest(value)
        rows.append([high, nearest(Fraction(value) / Fraction(high) - 1)])
    table('POWERS', rows, 'Two to i/128, and how much of itself it lacks.')
    rows, octaves = [], []
    for i in range(128):
        # The stretch of 0.6875..1.375 that has this place.
        low = Fraction(11, 16) + Fraction(i, 256) if i < 80 else 1 + Fraction(i - 80, 128)
        mid = low + (Fraction(1, 512) if i < 80 else Fraction(1, 256))
        by = Fraction(1) if i in (79, 80) else short(1 / mid, 9)
        value = -(D(by.numerator) / D(by.denominator)).ln()
        high = short(value, 42)
        rows.append([float(by), float(high), nearest(Fraction(value) - high)])
        octaves.append([float(by), nearest(value / LN2)])
    table('LOGS', rows, 'What brings a number near one, and minus its logarithm in two parts.')
    table('OCTAVES', octaves, 'The same in octaves, for results in single precision.')
    # 80 digits are too few for the long one, so work it out in whole numbers.
    words = []
    # Close to zero it is x + x^3 (two of these by x^2), to be right in every digit.
    third, fifth = fit(lambda z: (tanh(z.sqrt()) / z.sqrt() - 1) / z, D(1) / 32 ** 2, 2)
    rows = [[0.0, 1.0, 0.0, third, 0.0, fifth, 0.0]]
    for i in range(1, 147):
        rows.append(fit(lambda d, i=i: tanh(D(i) / 16 + d), D(1) / 32, 7, D(-1) / 32))
    table('BENDS', rows, 'tanh(i/16 + x) by x, up to 1/32 either way, for results in single precision.')
    size = 64 * 20
    guard = size + 64

    def whole(n):
        total, term, k = 0, (1 << guard) // n, 0
        while term:
            total += term // (2 * k + 1) if k % 2 == 0 else -(term // (2 * k + 1))
            term //= n * n
            k += 1
        return total
    pi = 4 * (4 * whole(5) - whole(239))
    long = ((2 << (2 * guard)) // pi) >> (guard - size)
    for i in range(20):
        words.append(long >> (size - 64 * (i + 1)) & (1 << 64) - 1)
    print('/// The digits of two over pi behind the point, 64 bits in each.')
    print('#[rustfmt::skip]\npub static TWO_PER_PI: [u64; 20] = [')
    for word in words:
        print(f'    0x{word:016x},')
    print('];')


if __name__ == '__main__':
    main()
