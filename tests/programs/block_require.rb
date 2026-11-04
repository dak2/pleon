require_relative "require/blocks"

sum = 0
blk_upto(4) { |i| sum += i }
puts sum
puts blk_fold([1, 2, 3], 10) { |a, x| a + x * x }
count = 0
blk_twice { count += 1 }
puts count
total = 0
blk_relay(3) { |i| total += i * 10 }
puts total
evens = 0
blk_upto(6) do |i|
  next if i.odd?
  evens += i
end
puts evens
show = ->(i) { puts i } #: ^(Integer) -> void
blk_upto(2, &show)
blk_upto(2) do |i|
  j = 0
  while true
    j += 1
    break if j > 2
  end
  puts j
end
