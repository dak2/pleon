# Not CRuby's nil: where a `T` is needed, these raise like `fetch`.
class Reads
  def short(buf)
    (0...1).map { buf.slice!(9, 1) }
  end

  def none(xs)
    [xs.first]
  end

  def tail(xs)
    [xs.last]
  end
end

r = Reads.new
p r.none([1, 2]), r.tail([1, 2])
p r.short([1, 2])
