class CbpA
  T = [1, 2, 3, 4]
  def self.at(i) = T[i & 3]
  def at(i) = T[i & 3]
  def each_t
    yield T
  end
end

class CbpB
  U = [10, 20]
  def at(i) = U[i & 1]
  def self.from_a(i) = CbpA.at(i)
end

def pick(flag)
  o = flag ? CbpA.new : CbpB.new
  o.at(1)
end

def call_it(f) = f.call
def with_each(a)
  a.each_t { |t| p t }
end

lam = -> { CbpA.new.at(2) }
p call_it(lam)
p pick(true)
p pick(false)
p CbpB.from_a(3)
with_each(CbpA.new)
total = 0
[0, 1, 2].each { |i| total += CbpA.at(i) + CbpB.new.at(i) }
p total
