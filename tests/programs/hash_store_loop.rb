def hsl_square(i)
  i * i
end

def hsl_fill(n)
  h = { 0 => 0 }
  s = 0
  i = 0
  while i < n
    v = hsl_square(i)
    h[i & 255] = v
    s += v
    i += 1
  end
  s + h.size
end

def hsl_freeze_midway(n)
  h = { 0 => 0 }
  i = 0
  begin
    while i < n
      h[0] = i
      h.freeze if i == 2
      i += 1
    end
  rescue FrozenError => e
    puts e.message
  end
  i
end

puts hsl_fill(1000)
puts hsl_freeze_midway(10)
