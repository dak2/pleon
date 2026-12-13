s = 0
n = 10
until n == 0
  s += n
  n -= 1
end
puts s
i = 0
total = 0
while i < 4
  j = 0
  while j < i
    total += i * j
    j += 1
  end
  i += 1
end
puts total
k = 1
k *= 2 while k < 1000
puts k
