class Receivers
  def add(xs)
    xs.first + 1
  end

  def succ(xs)
    xs.first.succ
  end

  def sum(xs)
    xs[5, 2].sum
  end

  def right(xs)
    1 + xs.last
  end

  def cat(strs)
    "a" + strs.first
  end

  def index(xs, ys)
    xs[ys.first]
  end

  def size(xs)
    xs.slice(5, 2).size
  end

  def opt(x, ys)
    x + ys.first
  end

  def total(x, ys)
    x += ys.first
  end

  def ret(xs) = xs.first

  def paren(x, ys) = (x) + ys.first

  def conv(ys) = Integer(ys.last)
end

r = Receivers.new
begin
  r.add([])
rescue NoMethodError => e
  p e.message, e.backtrace
end
begin
  r.succ([])
rescue NoMethodError => e
  p e.message
end
begin
  r.sum([])
rescue NoMethodError => e
  p e.message
end
begin
  r.size([])
rescue NoMethodError => e
  p e.message
end
begin
  r.right([])
rescue TypeError => e
  p e.message
end
begin
  r.cat([])
rescue TypeError => e
  p e.message
end
begin
  r.index([1], [])
rescue TypeError => e
  p e.message
end
begin
  r.opt(1, [])
rescue TypeError => e
  p e.class
end
begin
  r.total(1, [])
rescue TypeError => e
  p e.class
  p e.backtrace
end
begin
  r.paren(1, [])
rescue TypeError => e
  p e.class
end
begin
  r.conv([])
rescue TypeError => e
  p e.class
end
p r.paren(1, [2]), r.conv([3])
p r.total(1, [2])
p r.add([1]), r.succ([1]), r.sum([0, 0, 0, 0, 0, 3]), r.right([2]), r.cat(["b"])
