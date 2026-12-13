class CbTable
  OPS = [10, 20, 30]
  BASE = 100

  def self.op(i, n)
    puts OPS[i] + n
  end

  def read = LATE

  LATE = 7

  op(0, 1)
  op(2, BASE)
  [1, 2].each { |i| op(i, i) }
  puts "loaded"
end

module CbGreeter
  def self.hello(name) = puts("hello #{name}")
  hello("module")
  CbTable.op(1, 0)
end

puts CbTable.new.read
