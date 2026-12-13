class Osc
  def initialize(len)
    @len = len
    @freq = 0
  end

  def poke(data)
    if @len
      @len = (@len & 0x0700) | (data & 0x00ff)
      update
    end
    @freq
  end

  def tick
    return -1 unless @len
    @len + 1
  end

  def high?
    return false unless @len && @len > 3
    (@len & 1) == 1
  end

  def masked
    sum = 0
    if @len
      [1, 2].each { |x| 2.times { sum += x } }
      sum += @len & 7
    end
    sum
  end

  def grouped
    return 0 unless @len
    sum = (@len & 7) + (2 * 3)
    sum + (@len & 3)
  end

  def cleared_before_yield
    v = 0
    if @len
      run { v = @len }
    end
    v + 1
  end

  def run
    @len = nil
    yield
  end

  def cleared_in_condition
    return @len > 3 if @len && clear == 0
    false
  end

  def clear
    @len = nil
    0
  end

  def update
    @freq = @len.to_i * 2
  end
end

class Wave
  def volume
    3
  end
end

class Channel
  def initialize
    @wave = Wave.new
  end

  def volume
    return @wave.volume if @wave && drop == 0
    -1
  end

  def drop
    @wave = nil
    0
  end
end

class Slots
  def initialize(b, v, s)
    @b = b
    @v = v
    @s = s
  end

  def same
    return false unless @b
    @b == true
  end

  def flipped
    return false unless @b
    !@b
  end

  def doubled
    if @v.is_a?(Float)
      @v * 2.0
    else
      -1.0
    end
  end

  def bumped
    if @v.is_a?(Float)
      @v += 1.0
      @v * 2.0
    else
      -1.0
    end
  end

  def mixed
    if @v.is_a?(Integer)
      @v += 0.5
    end
    @v
  end

  def banged
    if @s.is_a?(String)
      @s + "!"
    else
      "number"
    end
  end
end

class Loops
  def initialize(len, list)
    @len = len
    @list = list
    @ticks = 0
  end

  def summed(n)
    sum = 0
    if @len
      i = 0
      while i < n
        sum += @len & i
        i += 1
      end
      sum += @len
    end
    sum
  end

  def counted(n)
    return 0 unless @len
    i = 0
    until i >= n
      @ticks += @len
      i += 1
    end
    @ticks + @len
  end

  def trailing(n)
    return 0 unless @len
    i = 0
    begin
      i += @len
    end while i < n
    i
  end

  def nested
    return 0 unless @len && @list
    sum = 0
    i = 0
    while i < @list.size
      j = 0
      while j < @len
        sum += @list[i] + j
        j += 1
      end
      i += 1
    end
    sum + @len
  end

  def blocks(n)
    return 0 unless @len
    sum = 0
    i = 0
    while i < n
      [1, 2].each { |x| sum += x }
      i += 1
    end
    sum + @len
  end

  def echo(x)
    if @len
      i = 0
      while i < 2
        @ticks += @len & 7
        i += 1
      end
    end
    x
  end

  def clobbered_later(n)
    return 0 unless @len
    sum = @len & 7
    i = 0
    while i < n
      drop
      i += 1
    end
    sum
  end

  def drop
    @len = nil
  end

  def spun(x)
    if @len
      i = 0
      while i < 2
        bump
        i += 1
      end
    end
    x
  end

  def idle(n)
    return 0 unless @len
    i = 0
    while i < n
      i += 1
    end
    @len + i
  end

  def awaited
    return 0 unless @list
    @len = nil
    while @len.nil?
      fill
    end
    @len & 7
  end

  def awaited_trailing
    return 0 unless @list
    @len = nil
    begin
      fill
    end until @len
    @len & 7
  end

  def bump
    @ticks += 1
  end

  def fill
    @len = bump
  end
end

class Retests
  def initialize(len, flag, v, m)
    @len = len
    @flag = flag
    @v = v
    @m = m
    @ticks = 0
  end

  def branches
    out = 0
    if @len
      if @len
        out += 1
      end
      unless @len
        out += 100
      end
      out += 2 if @len
      out += 100 unless @len
      out += @len ? 4 : 100
      if false
        out += 100
      elsif @len
        out += 8
      end
      case
      when @len then out += 16
      end
      out += @len
    end
    out
  end

  def operators
    return 0 unless @len
    return 0 unless @len
    out = 0
    out += 1 if @len && @len > 3
    out += 2 if @len || false
    out += 4 if (@len) && !!@len
    out += 8 if !@len
    out += 16 if not @len
    out += @len || 100
    out += (@len || 100) & 1
    @len || raise("nil")
    out + @len
  end

  def nil_tests
    return [] unless @len
    out = [@len.nil?, @len == nil, @len != nil, !@len.nil?]
    out << true if @len.nil?
    out << false unless @len == nil
    out
  end

  def loops(n)
    return 0 unless @len
    i = 0
    while @len && i < n
      i += 1
    end
    until !@len || i >= 2 * n
      i += 1
    end
    begin
      i += 1
    end while @len && i < 3 * n
    i += 1 while @len && i < 4 * n
    while i < 5 * n
      i += 1 if @len
      i += 100 if @len.nil?
    end
    i + @len
  end

  def churned(n)
    return 0 unless @len
    i = 0
    while @len && i < n
      bump
      i += 1
    end
    i
  end

  def drained
    return 0 unless @len
    while @len
      drain
    end
    @ticks
  end

  def generic(x)
    if @len
      i = 0
      while i < 2
        bump if @len
        i += 1
      end
    end
    x
  end

  def flags
    return "off" unless @flag
    out = ""
    out += "if " if @flag
    out += "unless " unless @flag
    out += "not " if !@flag
    out += "nil " if @flag.nil?
    out += "eq " if @flag == nil
    out += "or " if @flag || false
    both = @flag && true
    out += "and " if both
    while @flag
      out += "while"
      break
    end
    out
  end

  def numbers
    out = []
    if @v.is_a?(Float)
      out << 1 if @v.nil?
      out << 2 if @v.is_a?(Integer)
      p @v * 2.0
    end
    out
  end

  def mixed
    out = []
    if @m.is_a?(Integer)
      out << 1 if @m
      out << 2 if !@m
      out << 3 if @m.nil?
      out << 4 if @m == nil
      p @m + 1
      out << 5 if @m.is_a?(String)
      p(@m || 0)
    end
    if @m
      out << 6 if @m
      out << 7 if @m != nil
      p(@m || 0)
    end
    out
  end

  def drain
    @ticks += 1
    @len = nil if @ticks > 2
  end

  def bump
    @ticks += 1
  end
end

a = Osc.new(0x0123)
p a.poke(0x45), a.tick, a.high?, a.masked, a.grouped
b = Osc.new(nil)
p b.poke(0x45), b.tick, b.high?, b.masked
begin
  a.cleared_in_condition
rescue NoMethodError
  puts "nil >"
end
begin
  Osc.new(1).cleared_before_yield
rescue NoMethodError
  puts "nil +"
end
begin
  Channel.new.volume
rescue NoMethodError
  puts "nil volume"
end
s = Slots.new(true, 1.5, "s")
p s.same, s.flipped, s.doubled, s.bumped, s.banged
n = Slots.new(nil, 3, 3)
p n.same, n.flipped, n.doubled, n.bumped, n.banged
l = Loops.new(5, [1, 2])
p l.summed(4), l.counted(3), l.trailing(12), l.nested, l.blocks(2), l.clobbered_later(2)
m = Loops.new(nil, nil)
p m.summed(4), m.counted(3), m.trailing(12), m.nested, m.blocks(2), m.clobbered_later(2)
p l.echo("e"), l.echo(1), m.echo(2)
p s.mixed, n.mixed
k = Loops.new(5, [1, 2])
p k.spun("s"), k.spun(3), k.idle(2), k.awaited, k.awaited_trailing
p m.spun(4), m.idle(2), m.awaited, m.awaited_trailing
def retest(r)
  p r.branches, r.operators, r.nil_tests, r.loops(3), r.churned(2), r.generic("g")
  p r.flags, r.numbers, r.mixed, r.drained
end

retest(Retests.new(5, true, 1.5, 7))
retest(Retests.new(nil, nil, 2, nil))
retest(Retests.new(2, false, 3, "m"))
