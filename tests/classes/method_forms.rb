class MfBox
  def initialize(k)
    @k = k
  end

  def scale(x)
    x * @k
  end

  def run
    f = ->(x) { method(:scale).call(x) } #: ^(Integer) -> Integer
    g = [1, 2].map { |x| method(:scale).call(x) }
    [f.call(5), g[0], g[1], [3].map(&method(:scale))[0]]
  end
end

class MfTop
  def self.twice(x)
    x * 2
  end
  p [4].map(&method(:twice))
end

def mf_inc(x)
  x + 1
end

b = MfBox.new(10)
p [1, 2].map(&method(:mf_inc))
p [1, 2].map(&b.method(:scale))
p b.run

class MfTab
  def initialize
    @t = [nil] * 2
    @t[0] = [7, 8]
    @t[1] = method(:name)
  end

  def name(i)
    "n" + i.to_s
  end

  def at(i)
    @t[i][1]
  end
end

tab = MfTab.new
p tab.at(0)
p tab.at(1)
