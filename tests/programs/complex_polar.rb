iq = Complex.polar(0.5, Math::PI / 6 * 3)
iq += Complex.polar(1, 0.25)
iq -= Complex.polar(0.125, 1.5)
p iq.real, iq.imaginary
p((Complex.polar(2.0, 1.0) * iq.conjugate).real)
z = Complex.polar(3, 0.5)
p z.abs, z.arg

[0.0, Math::PI / 2, Math::PI, Math::PI / 2 + Math::PI].each do |theta|
  a = Complex.polar(0.5, theta)
  p a.real, a.imaginary, a.arg
end
zero = Complex.polar(0.0, 1.0)
p zero.real, zero.imaginary
p Complex.polar(-2.0, 0.0).arg

# Not printed: the last digit of hypot differs between libm builds.
big = Complex.polar(1e200, 1.0).abs
p big > 0.99e200 && big < 1.01e200
p Complex.polar(2.0, Math::PI / 2).abs, Complex.polar(2.0, Math::PI).abs

huge = Complex.polar(1e200, 0.0)
square = huge * huge
p square.real, square.imaginary
turned = Complex.polar(1e200, Math::PI / 2) * Complex.polar(1e200, Math::PI / 2)
p turned.real, turned.imaginary
endless = Complex.polar(1.0 / 0.0, 0.0)
p endless * Complex.polar(2.0, Math::PI / 2)
p Complex.polar(2.0, Math::PI) * endless
p endless - endless
skewed = Complex.polar(1.0 / 0.0, 1.0)
p skewed
p skewed.conjugate
p Complex.polar(0.0 / 0.0, 1.0)

w = Complex.polar(1.0, 0.5)
p w
puts w.to_s
p w.conjugate
p w.inspect, w.to_s
p Complex.polar(1.0, 0.0).conjugate
