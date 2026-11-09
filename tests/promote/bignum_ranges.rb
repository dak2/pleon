b = 18446744073709551616
(b..b + 2).each { |i| puts i }
p (b..b + 2).to_a
p (b...b + 2).to_a
puts (b..b + 2).sum
puts (1..b).sum
puts (1...b).size
puts (b..b + 2).size
puts (b + 3..b).size
puts (1..b).include?(b)
puts (1...b).include?(b)
puts (1..10).include?(b)
p (b..b + 2)
p (b...b + 2)
puts (b...b + 2).exclude_end?
puts (b..b + 2).exclude_end?
puts (b..b + 2).first
puts (b..b + 2).last
(b..b + 4).step(2) { |x| puts x }
(1..10).step(b) { |x| puts x }
p (b - 1..b + 1).map { |x| x * 2 }
p (b - 2..b + 2).select { |x| x.even? }
r = (b..b + 1)
p r
case b + 1
when 0..10 then puts "small"
when b..b + 5 then puts "big"
end
p (1..5).to_a
puts (1..100).sum
puts (3...3).size
begin
  (1..5).step(0) { |x| puts x }
rescue ArgumentError => e
  puts e.message
end
