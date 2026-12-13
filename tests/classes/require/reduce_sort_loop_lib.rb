def lib_total(xs)
  xs.reduce(0) { |s, x| s + x }
end

def lib_sorted(xs)
  xs.sort! { |x, y| y <=> x }
end

def lib_count(limit)
  n = 0
  loop do
    n += 1
    break if n >= limit
  end
  n
end
