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
