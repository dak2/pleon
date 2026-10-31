i = 0
odd = 0
while i < 10
  i += 1
  next if i % 2 == 0
  break if i > 7
  odd += i
end
puts odd
puts i

found = -1
[3, 8, 5, 10].each do |x|
  next if x < 5
  found = x
  break
end
puts found

puts [1, 2, 3, 4].map { |x| next 0 if x % 2 == 0; x * 10 }
puts [1, 2, 3, 4].select { |x| next false if x == 3; x > 1 }
[1, 2, 3].each { |x| break if x == 2 }
n = 10.times { |k| break k * 100 if k == 4 }
puts n
m = [5, 6, 7].map { |x| break [0] if x == 6; x }
puts m
s = 0
5.times do |a|
  5.times do |b|
    next if b > a
    break if b == 3
    s += b
  end
end
puts s

def each_entry(xs)
  i = 0
  while i < xs.size
    yield xs.fetch(i)
    i += 1
  end
end

def sum_until(xs, limit)
  t = 0
  each_entry(xs) do |x|
    break if t + x > limit
    t += x
  end
  t
end
puts sum_until([1, 2, 3, 4, 5], 7)

def find_big(xs)
  each_entry(xs) { |x| next if x < 10; puts "big #{x}" }
end
find_big([1, 20, 3, 40])

def scan_entries(xs)
  each_entry(xs) { |x| yield x }
  -1
end

def pick_big(xs)
  scan_entries(xs) { |x| break x * 2 if x > 2 }
end
puts pick_big([1, 5, 9])
puts pick_big([0])

[1, 2].map { |x| break "s" }
[1, 2].select { |x| break 5 }
puts "unused"
