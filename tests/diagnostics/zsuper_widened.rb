class ZsBase
  def number(v)
    p v + 1
  end

  def text(v)
    p v.size
  end
end

class ZsSub < ZsBase
  def number(v)
    v = "str" if v > 5
    super
  end

  def text(v)
    v = nil if v.size > 2
    super
  end
end

class ZsLoop < ZsBase
  def number(v)
    3.times do |i|
      super
      v = "str" if i == 1
    end
  end

  def text(v)
    ["s"].each { |v| super }
  end
end

# Names the defs above, so their errors stay errors.
[:number, :text].size
