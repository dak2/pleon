module CbcField
  PRIME = 2013265921
  HALF = PRIME - 1
  SCALE = 0.5
  ON = true

  def self.add(a, b) = (a + b) % PRIME
  def self.half = HALF
  def self.scaled(x) = ON ? x * SCALE : x
end

class CbcBag
  EMPTY = [0]
  PRIME = 7

  def initialize(items)
    @items = items
  end

  def items
    @items || EMPTY
  end

  def mod(x) = x % PRIME
end

p CbcField.add(2013265920, 5)
p CbcField.half
p CbcField.scaled(3.0)
p CbcBag.new(nil).items
p CbcBag.new([4, 5]).items
p CbcBag.new(nil).mod(10)
