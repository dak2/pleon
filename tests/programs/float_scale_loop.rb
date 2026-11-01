def scale_floats(xs, k)
  i = 0
  n = xs.size
  while i < n
    xs[i] *= k
    i += 1
  end
  xs
end

def skip_floats(xs, k)
  i = 0
  n = xs.size
  while i < n
    xs[i] *= k
    i += 2
  end
  xs
end

def count_upto(n)
  i = 0
  while i <= n
    i += 1
  end
  i
end

xs = Array.new(5, 1.5)
puts scale_floats(xs, 2.0)
puts skip_floats(xs, 2.0)
puts count_upto(3)
