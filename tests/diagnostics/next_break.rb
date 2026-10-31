i = 0
while i < 3
  i += 1
  next 1
end
while i < 6
  i += 1
  break i
end
puts [1, 2].map { |x| next "a" if x == 1; x }
puts 3.times { break "s" }
[1].select { |x| next 1 }
x = [1, 2].map { |v| break [0] }
