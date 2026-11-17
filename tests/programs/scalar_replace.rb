class SrPoint
  attr_reader :x, :y

  def initialize(x, y)
    @x = x
    @y = y
  end
end

class SrBox
  attr_accessor :v

  def initialize(v)
    @v = v
  end
end

class SrTag
  attr_reader :name, :n

  def initialize(n)
    @name = "tag"
    @n = n
  end
end

class SrChecked
  attr_reader :x

  def initialize(x)
    raise ArgumentError, "negative" if x < 0
    @x = x
  end
end

class SrBase
  attr_reader :x

  def initialize(x)
    @x = x
  end
end

class SrDouble < SrBase
  def x
    @x * 2
  end
end

class SrPlain < SrBase
end

class SrHolder
  attr_accessor :item

  def initialize
    @item = nil
  end
end

class SrAlias
  attr_reader :a, :b

  def initialize
    @a = @b = "s"
  end
end

class SrSkip
  attr_reader :x

  def initialize(a, x, y)
    @x = x
  end
end

def sr_alias
  t = SrAlias.new
  t.a << "x"
  t.b
end

def sr_skip(i)
  SrSkip.new(i, i + 1, i + 2).x
end

def sr_local(i)
  a = SrPoint.new(i, 2)
  b = SrPoint.new(i | 1, 2)
  if a.x == b.x && a.y == b.y
    1
  else
    0
  end
end

def sr_accessor(i)
  box = SrBox.new(i)
  box.v = box.v + 10
  box.v * 2
end

def sr_stored(list, i)
  p = SrPoint.new(i, i + 1)
  list << p
  p.x
end

def sr_held(h, i)
  p = SrPoint.new(i, 0)
  h.item = p
  p.x
end

def sr_returned(i)
  SrPoint.new(i, i * 3)
end

def sr_captured(i)
  p = SrPoint.new(i, 5)
  f = -> { p.y }
  f.call + p.x
end

def sr_describe(pt)
  pt.x * 100 + pt.y
end

def sr_passed(i)
  p = SrPoint.new(i, 7)
  sr_describe(p)
end

def sr_union(i)
  v = i.even? ? SrPoint.new(i, 1) : nil
  v.nil? ? -1 : v.x
end

def sr_tags(i)
  a = SrTag.new(i)
  b = SrTag.new(i + 1)
  "#{a.name + "!"} #{b.name} #{a.n + b.n}"
end

def sr_checked(i)
  c = SrChecked.new(i)
  c.x
rescue ArgumentError => e
  e.message.length
end

def sr_override(i)
  d = SrDouble.new(i)
  s = SrPlain.new(i)
  t = s.is_a?(SrBase) ? 1 : 0
  d.x + s.x + t
end

def sr_unused(i)
  p = SrPoint.new(i, 2)
  p.x
  p.y + 1
end

def sr_branch_write(i)
  box = SrBox.new(i)
  if i.even?
    box.v = i + 1
  else
    box.v = i * 3
  end
  box.v + 1
end

def sr_loop_write(n)
  box = SrBox.new(0)
  k = 0
  while k < n
    box.v = box.v + k
    k += 1
  end
  box.v
end

def sr_early_write(i)
  box = SrBox.new(i)
  box.v = 5
  x = i + 1
  box.v + x
end

def sr_in_loop(n)
  s = 0
  k = 0
  while k < n
    b = SrBox.new(k)
    b.v = b.v + 1
    s += b.v
    k += 1
  end
  s
end

total = 0
i = 0
while i < 2000
  total += sr_local(i) + sr_accessor(i)
  i += 1
end
puts total

list = []
puts sr_stored(list, 3)
puts list.size
holder = SrHolder.new
puts sr_held(holder, 4)
puts holder.item.nil?
r = sr_returned(5)
puts r.y
puts sr_captured(6)
puts sr_passed(8)
puts sr_union(10)
puts sr_union(11)
puts sr_tags(1)
puts sr_tags(2)
puts sr_checked(9)
puts sr_checked(-1)
puts sr_override(4)
puts sr_alias
puts sr_skip(3)
puts sr_unused(3)
puts sr_branch_write(4)
puts sr_branch_write(5)
puts sr_loop_write(10)
puts sr_early_write(7)
puts sr_early_write(4611686018427387903)
puts sr_in_loop(6)
