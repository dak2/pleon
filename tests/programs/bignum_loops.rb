big = 18446744073709551616
big.upto(big + 2) { |i| puts i }
(big - 1).upto(big) { |i| puts i * 2 }
3.upto(1) { |i| puts i }
(-big).times { |i| puts i }
total = 0
5.times { |i| total = total + i }
puts total
(4611686018427387902).upto(4611686018427387905) { |i| puts i }
x = 1
60.times { x = x * 7 }
puts x
sum = 0
1.upto(100) { |i| sum = sum + i * i }
puts sum
r = 3.times { }
puts r
puts big.upto(big + 1) { }
