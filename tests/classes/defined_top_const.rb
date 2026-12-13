DEF_TOP_NUM = 4
DEF_TOP_LIST = [1, 2]

class DefTopReader
  def read
    [defined?(DEF_TOP_NUM), defined?(DEF_TOP_LIST), defined?(DEF_TOP_NOPE), defined?(::DEF_TOP_NUM)]
  end
end

p defined?(DEF_TOP_NUM)
p DefTopReader.new.read
p defined?(DEF_TOP_LATE)
DEF_TOP_LATE = 1.5
p defined?(DEF_TOP_LATE)
puts(defined?(DEF_TOP_NUM) ? "num" : "none")
