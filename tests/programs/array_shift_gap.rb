a = []
i = 0
while i < 70000
  a.push(i)
  i += 1
end
sum = 0
n = 0
while n < 66000
  sum += a.shift
  n += 1
end
a.push(-1)
puts sum
puts a.size
puts a[0]
puts a[-1]
puts a.shift
