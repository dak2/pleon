FOLDED = 4611686018427387903 + 1

def show_folded
  puts FOLDED
  puts FOLDED + 1
end


max = 4611686018427387903
min = -4611686018427387904
puts max + 1
puts min - 1
puts max + 1 - 1
puts min - 1 + 1
puts (max + 1) == 2 * 2305843009213693952
puts -min
puts min.abs
puts (-(min - 1)).abs
puts max * 2
puts min * 2
puts max * max
puts min * min
puts min * max
puts (max * max) - 0 == max * max
two63 = (max + 1) * 2
puts two63
puts two63 - 1
puts -two63
puts two63 * 2
two64 = two63 * 2
puts two64 - two64
puts (two64 - two64).zero?
puts two64 + -two64 * 2
puts two64 > max
puts -two64 < min
puts two64 >= two64 * 1
puts two64 <= two63
puts two64 == two63 * 2
puts two64 != two63 * 2
puts two64 == two63
puts two63 * 2 - two64 == 0
puts "#{two64} and #{-two64}"
puts two64.to_s.length
p two64
print two64
puts ""
x = 1
i = 0
while i < 70
  x = x * 3
  i += 1
end
puts x
puts x.succ
puts (-x).pred

show_folded
