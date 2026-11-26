# Not CRuby's nil: `[].first` where a `T` is needed raises like `fetch(0)`.
class Firsts
  def none(xs)
    [xs.first]
  end
end

f = Firsts.new
p f.none([3])
p f.none([])
