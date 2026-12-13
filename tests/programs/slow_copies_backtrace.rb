def scb_inner(a, i)
  a.fetch(i)
end

def scb_helper(a, i)
  scb_inner(a, i) + 1
end

a = [1, 2, 3]
acc = 4611686018427387900
k = 0
while k < 10
  acc += scb_helper(a, k)
  k += 1
end
puts acc
