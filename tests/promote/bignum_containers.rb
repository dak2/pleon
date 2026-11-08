class Acc
  def initialize
    @total = 1
  end

  def add(n)
    @total = @total * n + 1
  end

  def total
    @total
  end
end

big = (4611686018427387903 + 1) * (4611686018427387903 + 1)
h = {}
h[big] = "big"
h[big + 0] = "same"
h[1] = "one"
h[-big] = "neg"
puts h.size
puts h[big * 1]
puts h.key?(big * 2)
p h
puts h.fetch(-big)
begin
  h.fetch(big * 3)
rescue KeyError => e
  puts e.message
end
xs = [1, big, -big, 0]
xs << big * big
p xs
puts xs[1] == big
puts xs.size
acc = Acc.new
i = 0
while i < 40
  acc.add(1000003)
  junk = big * i
  i += 1
end
puts acc.total
maybe = nil #: Integer?
puts maybe.nil?
maybe = big
puts maybe
mixed = [big, "s"] #: Array[Integer | String]
p mixed
puts mixed[0]
begin
  puts xs[big]
rescue RangeError => e
  puts e.message
end
