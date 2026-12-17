class RecordSprites
  def initialize
    @cache = Array.new(3) { { y: 0xff, x: 0xff, flags: 0 } }
  end

  def put(i, y, x, flags)
    @cache[i][:y] = y
    @cache[i][:x] = x
    @cache[i][:flags] = flags
  end

  def sorted_xs
    sprites = @cache.dup
    sprites.sort! { |a, b| b[:x] <=> a[:x] }
    sprites.map { |s| s[:x] }
  end

  def flag_bits
    @cache.sum { |s| s[:flags] & 3 }
  end
end

def record_label(item, i)
  "#{i}:#{item[:title]}=#{item[:price]}@#{item[:rate]}"
end

def record_total(items)
  items.sum { |it| it[:price] }
end

class RecordTicket
  def initialize
    @t = { id: 1, status: :open }
  end

  def close
    @t[:status] = :closed
    @t[:status]
  end

  def hash_p
    @t.is_a?(Hash)
  end
end

def record_kind(pt)
  pt.is_a?(Hash) ? "hash #{pt[:px]}" : "none"
end

def record_point(pt)
  pt ? pt[:px] + pt[:py] : -1
end

items = (0...4).map { |i| { title: "item#{i}", price: i * 3, rate: i * 0.5 } }
items.each_with_index { |it, i| puts record_label(it, i) }
puts record_total(items)

alias_of = items[1]
alias_of[:price] = 100
alias_of[:title] << "!"
puts record_label(items[1], 1)
puts record_total(items)

s = RecordSprites.new
s.put(0, 10, 7, 1)
s.put(1, 20, 30, 2)
s.put(2, 30, 3, 7)
p s.sorted_xs
p s.flag_bits
puts record_point({ px: 2, py: 5 })
puts record_point(nil)
puts record_kind({ px: 4, py: 0 })
puts record_kind(nil)
t = RecordTicket.new
p t.close
p t.hash_p
