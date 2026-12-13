def xr_loop(start, n)
  v = start
  i = 0
  while i < n
    v = (v ^ i) + 1
    v = (v ^ i) + 1
    i += 1
  end
  v
end

def xr_mixed(a, b)
  (a ^ b) + (b ^ a) + (a ^ -1)
end

def xr_swapped(start, n)
  v = start
  i = 0
  while i < n
    v = (i ^ v) + 1
    i += 1
  end
  v
end

def xr_computed(start, n)
  v = start
  i = 0
  while i < n
    v = (v ^ (i + 3)) + 1
    i += 1
  end
  v
end

def xr_literal(a, b)
  (5 ^ a) + ((a + 1) ^ b)
end

class Acc
  def initialize
    @total = 1
  end

  def add(n)
    @total = (@total ^ n) + 1
  end

  def total
    @total
  end
end

def xr_ivar(n)
  acc = Acc.new
  i = 0
  while i < n
    acc.add(i)
    i += 1
  end
  acc.total
end

def xr_computed_pair(a, b)
  (a + 1) ^ (b + 2)
end

def xr_literals
  (5 ^ 3) + (-4 ^ 9)
end

def xr_zero(a)
  (a ^ 0) + (0 ^ a)
end

def xr_live(a, b)
  v = a ^ b
  s = xr_ivar(3)
  v + s
end

puts xr_loop(1, 1000)
puts xr_loop(4611686018427387900, 20)
puts xr_loop(-4611686018427387904, 20)
puts xr_loop(-7, 50)
puts xr_mixed(4611686018427387903, -4611686018427387904)
puts xr_mixed(12345, -678)
puts xr_mixed(4611686018427387904, 3)
puts xr_swapped(1, 1000)
puts xr_swapped(4611686018427387900, 20)
puts xr_computed(1, 1000)
puts xr_computed(-4611686018427387904, 20)
puts xr_literal(7, -9)
puts xr_literal(4611686018427387903, 2)
puts xr_ivar(1000)
puts xr_ivar(0)
puts xr_computed_pair(7, -9)
puts xr_computed_pair(4611686018427387903, 2)
puts xr_computed_pair(4611686018427387904, 5)
puts xr_literals
puts xr_zero(12345)
puts xr_zero(-4611686018427387904)
puts xr_zero(4611686018427387904)
puts xr_live(12345, -678)
puts xr_live(4611686018427387903, 2)
