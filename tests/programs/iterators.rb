sum = 0
10.times { |i| sum += i }
puts sum

3.upto(5) do |i|
  puts i
end

a = [1, 2, 3]
a.each { |x| puts x * 10 }
a.each_with_index { |x, i| puts x + i }
puts a.map { |x| "n#{x}" }
puts a.select { |x| x % 2 == 1 }
puts a.filter { |x| x > 1 }.size

# Like Ruby, `each` runs to the array's current end.
n = 0
a.each do |x|
  a << x + 3 if a.size < 6
  n += 1
end
puts n

# A block parameter shadows the outer local; block locals stay inside.
x = 100
[7, 8].each { |x| y = x; puts y }
puts x

total = 0
3.times do |i|
  3.times { |j| total += i * j }
end
puts total

def first_even(xs)
  xs.each { |x| return x if x % 2 == 0 }
  -1
end
puts first_even([1, 3, 4, 5])
puts first_even([1])

puts 2.times { }
puts [[1, 2], [3]].map { |r| r.size }
