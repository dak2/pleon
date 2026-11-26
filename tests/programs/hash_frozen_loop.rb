# frozen_string_literal: true

def hfl_lock(h)
  h.freeze
end

def hfl_once
  yield
end

def hfl_fill(h, n)
  i = 0
  while i < n
    h[i] = i
    i += 1
  end
  h.size
end

def hfl_print(h, n)
  i = 0
  while i < n
    puts i
    h[i] = i
    i += 1
  end
  i
end

def hfl_late(h, n)
  i = 0
  while i < n
    h[i] = i if i > 100
    i += 1
  end
  i
end

def hfl_maybe(h, n)
  i = 0
  while i < n
    h[i] = i if h
    i += 1
  end
  i
end

def hfl_delete(h, n)
  i = 0
  while i < n
    h.delete(i)
    i += 1
  end
  h.size
end

def hfl_direct(n)
  h = { 0 => 0 }
  i = 0
  begin
    while i < n
      h[i] = i
      h.freeze if i == 2
      i += 1
    end
  rescue FrozenError => e
    puts e.message
  end
  i
end

def hfl_alias(n)
  h = { 0 => 0 }
  g = h
  i = 0
  begin
    while i < n
      h[0] += 1
      g.freeze if i == 2
      i += 1
    end
  rescue FrozenError => e
    puts e.message
  end
  i
end

def hfl_callee(n)
  h = { 0 => 0 }
  i = 0
  begin
    while i < n
      h[i] ||= i
      h.delete(i + 100)
      hfl_lock(h) if i == 2
      i += 1
    end
  rescue FrozenError => e
    puts e.message
  end
  i
end

def hfl_each(n)
  h = { 0 => 0 }
  i = 0
  begin
    while i < n
      h[i] = i
      [i].each { |j| h.freeze if j == 2 }
      i += 1
    end
  rescue FrozenError => e
    puts e.message
  end
  i
end

def hfl_yield(n)
  h = { 0 => 0 }
  i = 0
  begin
    while i < n
      h[i] = i
      hfl_once { h.freeze if i == 2 }
      i += 1
    end
  rescue FrozenError => e
    puts e.message
  end
  i
end

def hfl_lambda(n)
  h = { 0 => 0 }
  lock = -> { h.freeze }
  i = 0
  begin
    while i < n
      h[i] = i
      lock.call if i == 2
      i += 1
    end
  rescue FrozenError => e
    puts e.message
  end
  i
end

def hfl_locker(h)
  Fiber.new do
    h.freeze
    Fiber.yield(1)
    0
  end
end

def hfl_fiber(n)
  h = { 0 => 0 }
  fiber = hfl_locker(h)
  i = 0
  begin
    while i < n
      h[i] = i
      fiber.resume if i == 2
      i += 1
    end
  rescue FrozenError => e
    puts e.message
  end
  i
end

def hfl_nested(n)
  h = { 0 => 0 }
  i = 0
  begin
    while i < n
      j = 0
      while j < 3
        h[j] = i
        j += 1
      end
      hfl_lock(h) if i == 1
      i += 1
    end
  rescue FrozenError => e
    puts e.message
  end
  i
end

def hfl_reentered(n)
  h = { 0 => 0 }
  i = 0
  begin
    while i < n
      hfl_fill(h, 2)
      hfl_fill(h, i)
      h.freeze if i == 2
      i += 1
    end
  rescue FrozenError => e
    puts e.message
  end
  i
end

def hfl_big(h, n)
  s = 4_000_000_000_000_000_000
  i = 0
  while i < n
    s += 400_000_000_000_000_000
    h[i] = i
    i += 1
  end
  s + h.size
end

def hfl_rescued(n)
  h = { 0 => 0 }
  i = 0
  misses = 0
  while i < n
    begin
      h[i] = i
    rescue FrozenError
      misses += 1
    end
    h.freeze if i == 2
    i += 1
  end
  misses
end

puts hfl_fill({ 0 => 0 }, 5)
puts hfl_fill({ 0 => 0 }.freeze, 0)
begin
  hfl_fill({ 7 => 7 }.freeze, 3)
rescue FrozenError => e
  puts e.message
end
begin
  hfl_print({ 8 => 8 }.freeze, 3)
rescue FrozenError => e
  puts e.message
end
puts hfl_late({ 0 => 0 }.freeze, 50)
puts hfl_maybe(nil, 3)
puts hfl_maybe({ 0 => 0 }, 3)
puts hfl_maybe({ 0 => 0 }.freeze, 0)
begin
  hfl_maybe({ 9 => 9 }.freeze, 3)
rescue FrozenError => e
  puts e.message
end
puts hfl_delete({ 0 => 0, 5 => 5 }, 3)
puts hfl_delete({ 0 => 0 }.freeze, 0)
begin
  hfl_delete({ 4 => 4 }.freeze, 3)
rescue FrozenError => e
  puts e.message
end
puts hfl_direct(10)
puts hfl_alias(10)
puts hfl_callee(10)
puts hfl_each(10)
puts hfl_yield(10)
puts hfl_lambda(10)
puts hfl_fiber(10)
puts hfl_nested(10)
puts hfl_reentered(10)
puts hfl_big({ 0 => 0 }, 6)
begin
  hfl_big({ 6 => 6 }.freeze, 6)
rescue FrozenError => e
  puts e.message
end
puts hfl_rescued(8)

word = "word"
word.freeze
word.freeze
puts word.frozen?
built = "a" + "b"
puts built.frozen?
built.freeze
built.freeze
puts built.frozen?
