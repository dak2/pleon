i = 0
begin
  i += 1
end while i < 3
puts i

begin
  i += 10
end while false
puts i

n = 5
begin
  n -= 1
  next if n == 3
  puts n
end until n <= 1

j = 0
begin
  j += 1
  break if j == 2
end while true
puts j

n = 5
begin
  n -= 1
  next if n == 3
end until n <= 3
puts n

begin
  x = 3
end while x < 1
puts x

begin
  y = 7
end until y > 1
puts y
