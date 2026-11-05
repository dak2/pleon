def check_maybe(n)
  if n > 0
    n
  end
end

x = check_maybe(3)
y = check_maybe(0)
a = [10, 20, 30]
puts x + 1
puts x.abs
puts a[x - 2]
begin
  puts y + 1
rescue NoMethodError => e
  puts e.message
end
begin
  puts y.abs
rescue NoMethodError => e
  puts e.message
end
begin
  puts 1 + y
rescue TypeError => e
  puts e.message
end
begin
  puts a[y]
rescue TypeError => e
  puts e.message
end
begin
  a[y] = 1
rescue TypeError => e
  puts e.message
end
begin
  puts 2 < y
rescue ArgumentError => e
  puts e.message
end
puts y == nil
