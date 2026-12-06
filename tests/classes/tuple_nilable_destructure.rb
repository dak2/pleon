class NilTuple
  def self.pick(ok)
    ok ? [1, :a] : nil
  end

  def self.go(ok)
    a, b = pick(ok)
    p a, b
  end

  def self.fetch(h, k)
    x, y = h[k]
    p x, y
    i, j = [5, 6][0], [7, 8][1]
    p i, j
  end
end
NilTuple.go(true)
NilTuple.go(false)
NilTuple.fetch({ 1 => [2, 3] }, 1)
NilTuple.fetch({ 1 => [2, 3] }, 9)
