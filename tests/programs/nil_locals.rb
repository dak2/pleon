def local_first(xs)
  found = nil
  i = 0
  while i < xs.size
    found = xs[i] if xs[i] > 2
    i = i + 1
  end
  found
end

def local_last(xs)
  best = 0
  i = 0
  while i < 3
    best = xs[i]
    i = i + 1
  end
  best
end

p local_first([1, 5, 3])
p local_first([1, 2])
p local_last([4, 5, 6])
p local_last([4])
best = 7
best = local_first([0])
p best
