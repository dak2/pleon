def asc(xs)
  xs.sort_by { |x| x }
end

def desc(xs)
  xs.sort_by { |x| -x }
end

xs = [3, 1.5, 1, 1.0, -2, 2.25, 4611686018427387904, 0.5, 1]
p asc(xs)
p desc(xs)
p asc([3, 1.5])
