counts = [-100, -64, -63, -62, -1, 0, 1, 2, 61, 62, 63, 64, 65, 100]
values = [0, 1, -1, 3, -3, 4611686018427387903, -4611686018427387904]
values.each do |x|
  counts.each do |n|
    puts "#{x} << #{n} = #{x << n}"
    puts "#{x} >> #{n} = #{x >> n}"
  end
end
[4611686018427387903, 1000].each do |n|
  puts 0 << n
  puts 5 >> n
  puts(-5 >> n)
end
[-4611686018427387904, -1000].each do |n|
  puts 0 >> n
  puts 5 << n
  puts(-5 << n)
end
counts.each { |n| puts "#{1 << n} #{-1 << n} #{3 << n} #{-3 << n} #{0 << n}" }
[60, 61, 62].each { |n| puts "#{1 << n} #{-1 << n} #{3 << n} #{-3 << n}" }
big = 1 << 80
counts.each { |n| puts big >> n }
y = 0b1011
i = 0
while i < 62 && (y & 1 << i) != 0 || i < 4
  puts "#{i}: #{y >> i} #{1 << i} #{-1 << i}"
  i += 1
end
k = 0
total = 0
62.times do |j|
  total += 1 << j
  k += -3 >> j
end
puts total
puts k
edges = [1 << 61, (1 << 62) - 1, -(1 << 62), -(1 << 61), 3, -3, 0]
edges.each do |v|
  [0, 1, 2, 60, 61, 62, 63].each { |n| puts "#{v} << #{n} = #{v << n}" }
end
w = [1, -1, 5]
62.times do |j|
  x = w[j % 3]
  puts x << j
end
puts((1 << 61) << 1)
puts((-(1 << 62)) << 1)
puts(((1 << 62) - 1) << 1)
