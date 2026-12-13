def __array_count_of(a, v)
  n = 0
  a.each { |x| n += 1 if x == v }
  n
end

def __array_count_by(a)
  n = 0
  a.each { |x| n += 1 if yield(x) }
  n
end

def __array_sum(a)
  s = 0
  a.each { |x| s += x }
  s
end

def __array_sum_by(a)
  s = 0
  a.each { |x| s += yield(x) }
  s
end

def __array_any?(a)
  a.each { |x| return true if yield(x) }
  false
end

def __array_all?(a)
  a.each { |x| return false unless yield(x) }
  true
end

def __array_none?(a)
  a.each { |x| return false if yield(x) }
  true
end

def __array_find_index(a)
  i = 0
  a.each do |x|
    return i if yield(x)
    i += 1
  end
  nil
end

def __array_sort_by(a)
  keys = a.map { |x| yield(x) }
  a.__sort_by(keys)
end

def __array_include?(a, v)
  a.each do |x|
    if x.nil?
      return true if v.nil?
    elsif v.nil?
      nil
    elsif x == v
      return true
    end
  end
  false
end

def __array_fill(a, v)
  if a.size > 0
    a[0] = v
    a.__fill_first
  end
  a
end

def __array_concat(a, b)
  n = a.size
  a.__splice(n, n, b)
end

def __array_replace(a, b)
  a.__splice(0, a.size, b)
end

def __array_plus(a, b)
  r = a.__with_capacity(a.size + b.size)
  r.__splice(0, 0, a)
  n = r.size
  r.__splice(n, n, b)
end

def __array_times(a, n)
  raise ArgumentError, "negative argument" if n < 0
  len = a.size
  # Not for a Bignum: narrowing it below raises RangeError first, as CRuby's NUM2LONG does.
  if len > 0 && n > 1152921504606846975 / len && n <= 9223372036854775807
    raise ArgumentError, "argument too big"
  end
  a.__times(n)
end

def __array_reverse(a)
  a.dup.reverse!
end

def __array_rotate!(a, n)
  len = a.size
  return a if len == 0
  k = n % len
  a.__rotate(k) if k != 0
  a
end

def __array_join(a, sep)
  s = +""
  i = 0
  n = a.size
  while i < n
    s << sep if i > 0
    s << a.fetch(i).to_s
    i += 1
  end
  s
end

def __array_join0(a)
  s = +""
  a.each { |x| s << x.to_s }
  s
end

def __array_slice(a, start, len)
  n = a.size
  start += n if start < 0
  return nil if start < 0 || start > n || len < 0
  len = n - start if start + len > n
  a.__slice(start, len)
end

def __array_slice!(a, start, len)
  n = a.size
  start += n if start < 0
  return nil if start < 0 || start > n || len < 0
  len = n - start if start + len > n
  r = a.__slice(start, len)
  a.__splice(start, start + len, r.__slice(0, 0))
  r
end

def __array_splice(a, start, len, b)
  n = a.size
  if start < 0
    raise IndexError, "index #{start} too small for array; minimum: -#{n}" if start + n < 0
    start += n
  end
  raise IndexError, "negative length (#{len})" if len < 0
  m = b.size
  if start > n
    if m > 0
      c = b.__slice(0, m)
      a[start] = c.fetch(0)
      a.__splice(start + 1, start + 1, c.__slice(1, m - 1))
    else
      raise IndexError, "index #{start} past the end of an empty array" if n == 0
      a[start] = a.fetch(0)
      a.pop
    end
    return b
  end
  stop = start + len
  if stop > n
    stop = n
  elsif m == len
    # Not one shared call: this copy sees the call-site constant `len` as `m`.
    a.__splice(start, stop, b)
    return b
  end
  a.__splice(start, stop, b)
  b
end

def __array_sort(a)
  a.__sort_by(a)
end

def __array_transpose(a)
  a.__transpose
end

def __array_range(a, b, e)
  n = a.size
  i = b
  b += n if b < 0
  raise IndexError, "index #{i} outside of array bounds: #{-n}...#{n}" if b < 0 || b > n
  e += n if e < 0
  len = e + 1 - b
  len = 0 if len < 0
  len = n - b if len > n - b
  a.__slice(b, len)
end

def __array_range_excl(a, b, e)
  n = a.size
  i = b
  b += n if b < 0
  raise IndexError, "index #{i} outside of array bounds: #{-n}...#{n}" if b < 0 || b > n
  e += n if e < 0
  len = e - b
  len = 0 if len < 0
  len = n - b if len > n - b
  a.__slice(b, len)
end

def __str_hex(s)
  n = s.bytesize
  i = 0
  while i < n
    c = s.getbyte(i)
    break unless c == 32 || (c >= 9 && c <= 13)
    i += 1
  end
  neg = false
  if i < n
    c = s.getbyte(i)
    if c == 45 || c == 43
      neg = c == 45
      i += 1
    end
  end
  if i + 1 < n
    c = s.getbyte(i)
    x = s.getbyte(i + 1)
    i += 2 if c == 48 && (x == 120 || x == 88)
  end
  v = 0
  digit = false
  while i < n
    c = s.getbyte(i)
    d = if c >= 48 && c <= 57
          c - 48
        elsif c >= 97 && c <= 102
          c - 87
        elsif c >= 65 && c <= 70
          c - 55
        else
          -1
        end
    if d >= 0
      v = v * 16 + d
      digit = true
    elsif c == 95 && digit && i + 1 < n
      break if s.getbyte(i + 1) == 95
    else
      break
    end
    i += 1
  end
  neg ? -v : v
end

def __array_reduce(a, acc)
  a.each { |x| acc = yield(acc, x) }
  acc
end

def __array_sort_with!(a)
  n = a.size
  return a if n < 2
  src = a.dup
  # Not assigned first in the loops: a local a loop assigns may be nil after it.
  i = j = m = e = l = r = k = s = hi = 0
  # Not `n <= 16` alone: a longer array sorts runs of 16 by insertion first, then merges.
  s = 0
  while s < n
    hi = s + 16
    hi = n if hi > n
    i = s + 1
    while i < hi
      x = src[i]
      j = i
      while j > s && yield(src[j - 1], x) > 0
        src[j] = src[j - 1]
        j -= 1
      end
      src[j] = x
      i += 1
    end
    s = hi
  end
  if n > 16
    dst = src.dup
    w = 16
    while w < n
      i = 0
      while i < n
        m = i + w
        m = n if m > n
        e = m + w
        e = n if e > n
        l = i
        r = m
        k = i
        while k < e
          if l < m && (r >= e || yield(src[l], src[r]) <= 0)
            dst[k] = src[l]
            l += 1
          else
            dst[k] = src[r]
            r += 1
          end
          k += 1
        end
        i = e
      end
      t = src
      src = dst
      dst = t
      w *= 2
    end
  end
  a.__splice(0, a.size, src)
end

def __kernel_loop
  while true
    yield
  end
rescue StopIteration
  nil
end

def __array_flat_map(a)
  parts = a.map { |x| yield(x) }
  n = 0
  parts.each { |q| n += q.size }
  return [] if n == 0
  r = parts.fetch(0).__with_capacity(n)
  parts.each do |q|
    m = r.size
    r.__splice(m, m, q)
  end
  r
end

def __range_all?(b, m)
  (b..m).each { |x| return false unless yield(x) }
  true
end

def __range_any?(b, m)
  (b..m).each { |x| return true if yield(x) }
  false
end

def __range_none?(b, m)
  (b..m).each { |x| return false if yield(x) }
  true
end

def __array_uniq_by(a)
  keys = a.map { |x| yield(x) }
  kept = keys.__with_capacity(keys.size)
  r = a.__with_capacity(a.size)
  i = 0
  a.each do |x|
    k = keys.fetch(i)
    i += 1
    next if kept.include?(k)
    kept << k
    r << x
  end
  r
end

def __tuple_uniq_by!(a)
  r = a.uniq { |x| yield(x) }
  raise TypeError, "can't remove elements from a tuple" if r.size != a.size
  nil
end
