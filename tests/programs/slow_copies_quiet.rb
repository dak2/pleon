class Particle
  attr_reader :x
  def initialize(x, v)
    @x = x
    @v = v
  end
end

def q_g(p)
  p.x * 2.0
end

def q_f(p, n)
  t = 0.0
  j = 0
  while j < n
    t += q_g(p) * p.x + (j * 3).to_f
    t += q_g(p) / (p.x + 1.0)
    t -= p.x * 0.5
    t += (j % 7).to_f
    t += (j * 3).to_f
    j += 1
  end
  t
end

def q_sum(p, a, n)
  s = 0
  i = 0
  while i < n
    s += a[i] * 3
    s += q_f(p, i).to_i
    i += 1
  end
  s
end

p0 = Particle.new(2.0, 0.0)
a = Array.new(10) { |i| i }
acc = 4611686018427387900
k = 0
while k < 3
  acc += q_sum(p0, a, 10)
  k += 1
end
puts acc
