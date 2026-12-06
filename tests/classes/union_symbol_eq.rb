def pick(n)
  case n
  when 0 then :done
  when 1 then true
  when 2 then [1, 2]
  else nil
  end
end

def kind(n)
  n == 0 ? :a : [n, :b]
end

4.times do |i|
  v = pick(i)
  p [v == :done, v != :done, v == :other]
end
3.times do |i|
  k = kind(i)
  p [k == :a, k != :a]
end
opts = { a: 1, b: true, c: "x", d: false } #: Hash[Symbol, Integer | bool | String]
[:a, :b, :c, :d].each do |k|
  v = opts[k]
  p [v == true, v == false, v != true]
end
