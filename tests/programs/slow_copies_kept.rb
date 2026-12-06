# Callees recurse on a path these inputs never take, so release builds
# keep them as calls instead of inlining them.
def sck_shared(x)
  return sck_shared(x - 100) + 300 if x > 100

  x * 3
end

def sck_a(x)
  return sck_a(x - 100) + 300 if x > 100

  sck_shared(x) + 1
end

def sck_b(x)
  return sck_b(x - 100) + 300 if x > 100

  sck_shared(x) + 2
end

def sck_halve(x)
  if x < 1.0
    x
  else
    sck_halve(x / 2.0)
  end
end

def sck_use_halve(x)
  return sck_use_halve(x - 100) + 200 if x > 100

  sck_halve(x.to_f).to_i + x * 2
end

class WhenShape
  def area
    0
  end
end

class WhenSquare < WhenShape
  def initialize(side)
    @side = side
  end

  def area
    return area + 1 if @side > 100

    @side * @side
  end
end

def sck_direct(x)
  return sck_direct(x - 100) + 100 if x > 100

  WhenSquare.new(x).area + x
end

acc = 4611686018427387900
k = 0
while k < 5
  acc += sck_a(k) + sck_b(k)
  acc += sck_use_halve(k + 12)
  acc += sck_direct(k)
  k += 1
end
puts acc
