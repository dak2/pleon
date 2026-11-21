class CbsA
  K = 3
  ARR = [9]
  SUM = K + 1
  LIST = [K, 2]

  def arr
    yield ARR
  end

  def pick(x) = K

  def list = LIST

  def self.sum = SUM
end

class CbsB
  TWO = [2]
  K = 5
  def two = TWO
  def k = K
end

TOP = [1, 2]

def top_yield
  yield TOP
end

CbsA.new.arr { |a| p a }
p CbsA.new.pick("x")
p CbsA.new.pick(1.5)
p CbsA.new.list
p CbsA.sum
p CbsB.new.two
p CbsB.new.k
top_yield { |a| p a }
