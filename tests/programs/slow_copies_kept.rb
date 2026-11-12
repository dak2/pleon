def sck_shared(x)
  x * 3
end

def sck_a(x)
  sck_shared(x) + 1
end

def sck_b(x)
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
    @side * @side
  end
end

def sck_direct(x)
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
