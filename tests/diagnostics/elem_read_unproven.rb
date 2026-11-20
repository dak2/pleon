def eu_other(xs, ys, i)
  v = xs[i % ys.size]
  [v]
end

def eu_call(xs)
  v = xs[xs.pop.to_i % xs.size]
  [v]
end

def eu_nil(xs, i)
  [xs[i % xs.size]]
end

class EuMod
  def %(other)
    0
  end
end

def eu_user(xs, m)
  v = xs[m % xs.size]
  [v]
end

def eu_lit(xs)
  ys = [xs[0], xs[5]]
  ys
end
