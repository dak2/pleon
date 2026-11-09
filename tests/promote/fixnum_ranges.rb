j = 4611686018427387900
while j < 4611686018427387903
  j += 1
end
p j
p j + 1
i = 4611686018427387900
while i < 4611686018427387910
  i += 1
end
p i
s = 0
k = 0
while k < 1000
  s = s + k * k
  k += 1
end
p s
t = 0
(1..100).each { |x| t = t + (x % 7) * 4611686018427387 }
p t
a = [3, 1, 2]
n = 0
c = 0
while n < a.size
  c = c + a[n] * 1537228672809129301
  n += 1
end
p c
u = 1
40.times { |q| u = u * 3 + q }
p u
m = -4611686018427387904
p m - 1
