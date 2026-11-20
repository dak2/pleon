def iis_sum(a, k, n)
  s = 0
  i = 0
  while i < n
    s += a[(i - k) % a.size]
    i += 1
  end
  s
end

xs = [3, 5, 7, 11, 13]
puts iis_sum(xs, 3, 100)
puts iis_sum(xs, -4, 37)
puts iis_sum([42], 9, 10)
begin
  iis_sum([], 1, 1)
rescue ZeroDivisionError => e
  puts e.message
end
