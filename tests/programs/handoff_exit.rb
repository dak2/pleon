class HxAcc
  attr_accessor :step

  def initialize
    @step = 1
  end

  def run(start, n)
    sum = start
    i = 0
    while i < n
      sum = sum + step
      i += 1
    end
    sum
  end
end

def hx_bump(x)
  i = 0
  while i < 2
    x = x + 1
    i += 1
  end
  x
end

def hx_outer(n)
  s = 0
  i = 0
  while i < n
    s = s + hx_bump(4611686018427387900 + i) - 4611686018427387900
    i += 1
  end
  s
end

acc = HxAcc.new
total = 0
k = 0
while k < 3
  total = total + acc.run(4611686018427387900, 5) - 4611686018427387900
  k += 1
end
p total
p hx_outer(10)
p hx_outer(3)
p hx_bump(1)

class HxCell
  attr_accessor :v

  def initialize
    @v = 3
  end

  # Recurses on a path never taken, so release builds keep this a call.
  def sq
    return sq + 1 if @v < 0

    @v * @v
  end
end

cell = HxCell.new
t = 0
j = 0
while j < 6
  t = t + cell.sq % 1000
  cell.v = cell.v * 100000
  j += 1
end
p t
p cell.v
