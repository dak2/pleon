class Box
  attr_accessor :item
  attr_reader :weight

  def initialize(weight)
    @weight = weight
    @item = nil
  end
end

q = [Box.new(1)]
n = 0
while n < 3
  nq = []
  nq.push(q[0])
  nq.push(Box.new(n + 2))
  q = nq
  n += 1
end
puts q[0].weight
puts q[1].weight
puts q.size

tab = { "a" => Box.new(7) }
hq = [Box.new(5)]
hq2 = []
hq2.push(tab["a"])
hq2.push(hq[0])
hq = hq2
puts hq[0].weight
puts hq[1].weight
