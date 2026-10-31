def maybe(n)
  n
end

x = maybe(1)
if x
  x += 1
end
v = x && true
if x
  [1].each { |i| x = nil }
  puts x + 1
end
unless x.nil?
  x = maybe(2)
  puts x + 1
end
puts x.is_a?(Symbol)
if 5
  puts 1
end
