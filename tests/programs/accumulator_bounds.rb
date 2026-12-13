def ab_nested
  x = 0
  a = 0
  while a < 16
    b = 0
    while b < 16
      c = 0
      while c < 16
        x = x + 3
        c += 1
      end
      b += 1
    end
    a += 1
  end
  x
end

def ab_counted_by(n)
  x = 0
  i = 0
  while i < n
    x = x + 1
    i += 1
  end
  x
end

def ab_near_limit
  x = 4611686018427387900
  i = 0
  while i < 8
    x = x + 1
    i += 1
  end
  x
end

def ab_sum_of_counter
  s = 0
  i = 0
  while i < 1000
    j = 0
    while j < i
      s = s + j
      j += 1
    end
    i += 1
  end
  s
end

def ab_down
  x = 0
  i = 100
  while i > 0
    x = x - 7
    i -= 1
    next if i % 3 == 0
    x = x - 1
  end
  x
end

def ab_triple_nested(n)
  x = 0
  a = 0
  while a < n
    b = 0
    while b < n
      c = 0
      while c < n
        x = x - 1
        c += 1
      end
      b += 1
    end
    x = x - 1
    a += 1
  end
  x
end

def ab_unrelated_slow(n)
  x = 0
  a = 0
  while a < 16
    x = x + 3
    a += 1
  end
  y = n
  i = 0
  while i < 10
    y = y * 3
    i += 1
  end
  p y
  x
end

p ab_nested
p ab_counted_by("100".to_i)
p ab_near_limit
p ab_sum_of_counter
p ab_down
p ab_triple_nested("3".to_i)
p ab_unrelated_slow(2)
