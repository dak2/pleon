def holes_pad_it(xs, i)
  xs[i] = 7
end

def holes_get_it(xs, i)
  xs[i]
end

def holes_total(xs)
  t = 0
  i = 0
  while i < xs.size
    v = xs[i]
    t += v if v
    i += 1
  end
  t
end

def holes_cnt_nil(ss)
  n = 0
  i = 0
  while i < ss.size
    n += 1 if ss[i].nil?
    i += 1
  end
  n
end

def holes_run_loop(xs, n)
  t = 0
  i = 0
  while i < n
    holes_pad_it(xs, xs.size + 1) if i == n / 2
    j = 0
    while j < xs.size
      v = holes_get_it(xs, j)
      t += v.nil? ? 100 : v
      j += 1
    end
    i += 1
  end
  t
end

def holes_deep(ss, d)
  if d == 0
    ss[ss.size + 2] = "x"
    return holes_cnt_nil(ss)
  end
  a = holes_cnt_nil(ss)
  b = holes_deep(ss, d - 1)
  a + b + holes_cnt_nil(ss)
end

def holes_rsum(xs, i)
  return 0 if i >= xs.size
  v = xs[i]
  (v ? v : 0) + holes_rsum(xs, i + 1)
end

xs = [1, 2, 3]
puts holes_rsum(xs, 0)
puts holes_total(xs)
puts holes_run_loop(xs, 4)
p xs
puts holes_total(xs)
puts holes_rsum(xs, 0)

ss = ["a"]
puts holes_cnt_nil(ss)
puts holes_deep(ss, 2)
p ss

ys = [1]
puts holes_total(ys)
3.times { |i| ys[ys.size + 1] = i }
p ys[1]
puts holes_total(ys)
k = 0
while k < ys.size
  p ys[k]
  k += 1
end

f = ->(a) { a[a.size + 1] = 5 } #: ^(Array[Integer]) -> Integer
zs = [1]
f.call(zs)
p zs[1]
puts holes_total(zs)

ts = ["q"]
begin
  begin
    ts[3] = "w"
    raise "boom"
  rescue => e
    p ts[1]
    p ts[2].nil?
    puts holes_cnt_nil(ts)
  end
end
