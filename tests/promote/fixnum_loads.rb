class Fl
  def initialize(v)
    @v = v
  end

  def total(n)
    s = 0
    i = 0
    while i < n
      s = s + @v
      i += 1
    end
    s
  end
end

p Fl.new(3).total(5)
p Fl.new(2305843009213693952).total(3)
p Fl.new(4611686018427387904).total(2)
["42", "  -17abc", "+8", "1_000", "1__0", "_5", "", "-0", "4611686018427387903", "4611686018427387904", "-4611686018427387905", "99999999999999999999999", "12_34_5x"].each { |s| p s.to_i }
p (3..1).to_a
p (-2...2).to_a
p (4611686018427387902..4611686018427387905).to_a
p (1..10).sum
p (5..1).sum
p (4611686018427387903..4611686018427387904).sum

class Fr
  def initialize(v)
    @v = v
  end

  def total(n)
    s = 0
    i = 0
    while i < n
      s = @v + s
      i += 1
    end
    s
  end
end

p Fr.new(3).total(5)
p Fr.new(2305843009213693952).total(3)
p Fr.new(4611686018427387904).total(2)

class Fx
  attr_reader :v

  def initialize(v)
    @v = v
  end

  def get
    @v
  end

  def pre(n)
    x = @v
    s = 0
    i = 0
    while i < n
      s = x + s
      i += 1
    end
    s
  end

  def attr(o, n)
    s = 0
    i = 0
    while i < n
      s = o.v + s
      i += 1
    end
    s
  end

  def call(n)
    s = 0
    i = 0
    while i < n
      s = get + s
      i += 1
    end
    s
  end
end

fx = Fx.new(3)
p fx.pre(5)
p fx.attr(fx, 5)
p fx.call(5)
big = Fx.new(2305843009213693952)
p big.pre(3)
p big.attr(big, 3)
p big.call(3)

def step_first(n)
  s = 0
  i = 0
  while i < n
    s += i
    i = 1 + i
  end
  s
end

p step_first(10)

pair = [Fx.new(3), Fx.new(2305843009213693952)]
total = 0
k = 0
while k < 100
  total = total + pair[k % 2].attr(pair[(k + 1) % 2], k)
  k += 1
end
p total
