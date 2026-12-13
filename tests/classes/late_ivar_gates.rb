# A loop tests once what any iteration reads, itself and in the self calls
# it makes, and runs the warm checked body when one is unset.
class LateExtra
  def initialize(n)
    @n = n
  end

  def start
    @a = 1
    @b = 2
  end

  # Recurses on a path these inputs never take, so release keeps it a call.
  def bump(i)
    return bump(i - 100) + 1 if i > 100

    @b + i + @n
  end

  def run(k)
    i = 0
    s = 0
    while i < k
      s += @a + bump(i)
      i += 1
    end
    s
  end
end

class LateCond
  def initialize(n)
    @n = n
  end

  def start(debug)
    @total = 0
    @log = [0] if debug
  end

  # Recurses on a path these inputs never take, so release keeps it a call.
  def step(i)
    return step(i - 10_000) if i > 10_000

    @total = (@total + i * @n) & 0xffff
    @log << @total if i < 0
    @total
  end

  def run(lim)
    i = 0
    s = 0
    while i < lim
      s = (s + step(i)) & 0xffffff
      i += 1
    end
    s
  end
end

class LateMany
  def initialize(n)
    @n = n
  end

  def start
    @m0 = @n
    @m1 = @n + 1
    @m2 = @n + 2
    @m3 = @n + 3
    @m4 = @n + 4
    @m5 = @n + 5
    @m6 = @n + 6
    @m7 = @n + 7
    @m8 = @n + 8
    @m9 = @n + 9
  end

  def run(k)
    i = 0
    s = 0
    while i < k
      s += @m0 + @m1 + @m2 + @m3 + @m4 + @m5 + @m6 + @m7 + @m8 + @m9
      i += 1
    end
    s
  end
end

e = LateExtra.new(1)
begin
  e.run(2)
rescue NoMethodError => ex
  p ex.message
end
e.start
p e.run(3)

c = LateCond.new(3)
c.start(false)
p c.run(1000)
c.start(true)
p c.run(10)

m = LateMany.new(1)
m.start
p m.run(3)
