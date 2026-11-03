def pat_try_pair
  pair = [1, "x"] #: Array[Integer | String]
  pair => [Integer, Integer]
rescue NoMatchingPatternError => e
  puts e.message
end

def pat_try_key
  h = { a: 1 } #: Hash[Symbol, Integer]
  h => { b: }
  puts b
rescue NoMatchingPatternKeyError => e
  puts e.message
end

def pat_try_case
  xs = [1, 2]
  case xs
  in [a] if a > 0 then puts a
  end
rescue NoMatchingPatternError => e
  puts e.message
end

def pat_try_arms
  n = 5
  case n
  in 1 then puts "one"
  in 2 then puts "two"
  end
rescue NoMatchingPatternError => e
  puts e.message
end

def pat_try_rest
  h = { a: 1, b: 2 } #: Hash[Symbol, Integer]
  h => { a: Integer, **nil }
rescue NoMatchingPatternError => e
  puts e.message
end

pat_try_pair
pat_try_key
pat_try_case
pat_try_arms
pat_try_rest
begin
  nil_rest = { a: 1 } #: Hash[Symbol, Integer]
  nil_rest => { **nil }
rescue NoMatchingPatternError => e
  puts e.message
end
lim = 3
lim_flag = true
[
  -> { 5 => ^lim },
  -> { 5 => 0x10 },
  -> { 5 => 1_000 },
  -> { "b" => 'a' },
  -> { 2.5 => 1e3 },
  -> { "q" => ^(lim.to_s) },
  -> { false => ^lim_flag }
].each do |t|
  t.call
rescue NoMatchingPatternError => e
  puts e.message
end
xs = [1, 2, 3]
xs => [x, *]
puts x
xs => [_, _]
puts "unreachable"
