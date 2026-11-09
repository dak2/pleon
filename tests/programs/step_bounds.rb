max = 4611686018427387903

i = max - 3
n = max
steps = 0
while i < n
  i += 1
  steps += 1
end
puts i
puts steps

i = max - 3
n = max + 4
steps = 0
while i < n
  i += 1
  steps += 1
end
puts i
puts steps

i = max - 3
n = max + 4
while n > i
  i += 1
end
puts i

i = max - 2
while i <= max
  i += 1
end
puts i

i = max + 2
n = max + 6
while i < n
  i += 1
end
puts i

i = -max - 5
n = -max + 2
while i < n
  i = i + 1
end
puts i
