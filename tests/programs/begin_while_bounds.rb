max = 4611686018427387903

i = 0
n = 1000
begin
  i += 1
end while i < n
puts i

i = max - 3
n = max
steps = 0
begin
  i += 1
  steps += 1
end while i < n
puts i
puts steps

i = max - 3
n = max + 4
steps = 0
begin
  i += 1
  steps += 1
end while i < n
puts i
puts steps

i = max - 3
begin
  i += 1
end while i <= max
puts i

i = max - 5
n = max
steps = 0
begin
  i += 1
  next if i == max - 3
  steps += 1
end while i < n
puts steps

i = 0
begin
  i += 1
  break if i == 7
end while i < 100
puts i

i = max
begin
  i += 1
end while i < max
puts i

i = max + 2
n = max + 6
begin
  i += 1
end while i < n
puts i

i = 0
n = max + 4
begin
  i += 1
  break if i == 5
end while i < n
puts i

i = 0
n = max + 4
steps = 0
begin
  i += 1
  steps += 1
  i = max - 1 if i == 3
end while i < n
puts steps
puts i
