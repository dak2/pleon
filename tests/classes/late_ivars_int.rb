class LiLoop
  attr_reader :n

  def set(k)
    @n = k
  end

  def sum(m)
    j = 0
    while j < m
      @n += j
      j += 1
    end
    @n
  end

  def less
    @n < 3
  end

  def twice
    x = @n * 2
    x + 1
  end

  def both(o)
    @n + o
  end
end

class LiRange
  def reset
    @r = 1
  end

  def flip
    @r = 3
  end

  def twice
    @r + @r
  end

  def lt
    @r < 2
  end
end

l = LiLoop.new
begin
  l.sum(5)
rescue NoMethodError => e
  puts e.message
end
begin
  l.less
rescue NoMethodError => e
  puts e.message
end
begin
  l.twice
rescue NoMethodError => e
  puts e.message
end
begin
  l.both(1)
rescue NoMethodError => e
  puts e.message
end
l.set(10)
p l.sum(5)
p l.less
p l.twice
p l.both(4)
l.set(2**62)
p l.both(2**62)
p l.sum(3)

r = LiRange.new
begin
  r.twice
rescue NoMethodError => e
  puts e.message
end
begin
  r.lt
rescue NoMethodError => e
  puts e.message
end
r.reset
p r.twice
p r.lt
r.flip
p r.twice
p r.lt
