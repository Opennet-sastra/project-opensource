# Public Data Inventory

### 1. Academic Updates & News / Events
- Two separate banner feeds grouped under one module.
- Scrape announcement titles and original target URLs.
- Display updates as a simple list.
- Clicking an item redirects to its original website or PDF.
- **Type:** Dynamic | **Updates:** Periodic refresh.

### 2. Curriculum & Syllabus
- Each programme and academic batch has one consolidated Course Directory PDF.
- Extract semester-wise course information: subject code, subject title, L/T/P hours and credits.
- Display semester-wise subject lists, total semester credits and course details in the app.
- Preserve individual subject syllabus PDF URLs and provide a "View Full Syllabus" button that redirects to the university website.
- Store structured course data and PDF URLs as static application assets.
- **Type:** Static | **Updates:** Developer-triggered APK release.

### 3. Faculty Directory
- Organize faculty hierarchically: School → Department → Faculty.
- Scrape complete publicly available faculty profiles.
- Display: Profile picture, name, email, designation, department, educational qualifications, areas of interest and ORCID link.
- **Type:** Dynamic | **Updates:** Periodic refresh.

### 4. Academic Calendar
- Academic Calendar PDF maintained as a static application asset.
- No continuous scraping or synchronization.
- **Type:** Static | **Updates:** Developer-triggered APK release.

### **5. Mess Menu**

- Mess menu maintained as a static application asset.
- Display daily/weekly food menus.
- No continuous scraping or synchronization.
- **Type:** Static | **Updates:** Developer-triggered APK release.

# Private Data — Scraping Inventory

### **1. Student Profile**

|Field|Data collected|
|---|---|
|Student Name|Full name|
|Register Number|Student registration number|
|Profile Picture|Profile photo URL|
|Programme|Degree and programme name|
|Specialization|Specialization / branch|
|Current Semester|Current semester number|

_CGPA is excluded here; we'll collect it from the Examination section._

### **2. Courses (Current Semester)**

**Table A — Current Semester Courses**

|Field|Data collected|
|---|---|
|Course Code|Subject identifier|
|Description|Subject name|
|Semester|Semester number|
|Syllabus|Original PDF URL|

**Table B — GCR Details**

|Field|Data collected|
|---|---|
|Course Code|Course identifier|
|Description|Course name|
|Faculty|Faculty ID and name (both)|
|GCR Code|GCR code, if available|

### **3. End Semester Assessment**

|Field|Data collected|
|---|---|
|Serial Number|Row number|
|Course Code|Course identifier|
|Course Description|Subject name|
|Assessment Type|Conventional / Non-Conventional|
|Question Type|Question pattern type|
|Description|Examination pattern, marking scheme, question distribution and unit coverage|

_Preserve multiple assessment records for the same course._

### **4. Timetable**

**Table A — Weekly Timetable**

|Field|Data collected|
|---|---|
|Day|Monday to Saturday|
|Period|Period number|
|Time Slot|Start and end time|
|Course Code|Scheduled course|
|Section|Course section|

**Table B — Course & Faculty Details**

|Field|Data collected|
|---|---|
|Course Code|Course identifier|
|Description|Course name|
|Section|Assigned section|
|Faculty|Faculty name|
|Venue|Classroom / laboratory location|

_Preserve the exact day, period and course mapping, including empty periods._

### **5. Internal Marks**

**Table A — CIA Marks**

|Field|Data collected|
|---|---|
|Subject Code|Course identifier|
|Description|Subject name|
|CIA Mark|Overall CIA marks obtained|

**Table B — Internal Mark Details**

|Field|Data collected|
|---|---|
|Subject Code|Course identifier|
|Description|Subject name|
|Component|Individual assessment type|
|Mark Obtained|Marks secured|
|Maximum Mark|Maximum possible marks|


### **6. Attendance**

**Table A — Course-wise Attendance**

|Field|Data collected|
|---|---|
|Course Code|Subject identifier|
|Description|Subject name|
|Total Hours|Total conducted hours|
|Present Hours|Hours attended|
|Absent Hours|Hours missed|
|Attendance %|Attendance percentage|

**Table B — Cumulative Attendance**

|Field|Data collected|
|---|---|
|Month / Year|Attendance month|
|Present|Present count|
|Absent|Absent count|
|OD (Present)|On-duty present count|
|OD (Absent)|On-duty absent count|
|Medical|Medical count|

_Also collect overall attendance summary values wherever available._

### **7. Hour Wise Attendance**

|Field|Data collected|
|---|---|
|Attendance Date|Date of the class|
|Day|Day of the week|
|Hour / Period|Period number|
|Attendance Status|Present (P), Absent (A), or other displayed status|

**Additional summary information:**

- Total Hours Present

- Total Hours Absent (including leave)

- Total Hours on Leave

- Attendance Level / Status

- Attendance Percentage


_Extract the complete date-wise and period-wise attendance records._

### **8. Absent Details**

|Field|Data collected|
|---|---|
|Serial Number|Record number|
|Absent Date|Date of absence|
|Course Code|Subject identifier|
|Description|Subject name|
|Absent Hour|Exact period number missed|

_Preserve every individual absence record. Correlate the date and absent period with the Timetable to identify the exact class, faculty and venue where available._

### **9. Exam Schedule**

Extract the complete examination schedule table.

| Field        | Data collected                    |
| ------------ | --------------------------------- |
| Exam Date    | Scheduled examination date        |
| Exam Time    | Examination start and end time    |
| Subject Code | Course identifier                 |
| Description  | Subject name                      |
| Status       | Examination status (e.g. Present) |

### **10. Credits / Marks**

This page contains the student's complete academic performance history across all semesters.

**Table A — Marks & Grades Obtained**

|Field|Data collected|
|---|---|
|Semester|Semester number|
|Month / Year|Examination session|
|Course Code|Subject identifier|
|Description|Subject name|
|CIA|Overall CIA marks|
|Credit|Course credits|
|Grade|Awarded grade|

**Table B — SGPA Details**

|Field|Data collected|
|---|---|
|Semester|Semester number|
|SGPA|Semester Grade Point Average|

**Table C — Overall Academic Performance**

|Field|Data collected|
|---|---|
|CGPA|Cumulative Grade Point Average|

### **11. Fee Collections**

Extract the complete historical fee payment records across all semesters.

|Field|Data collected|
|---|---|
|Semester|Semester associated with payment|
|Institution|Institution name|
|Particulars|Fee type / payment description|
|Amount Collected|Amount paid|
|Collected Date|Date of payment|


### **12. Fee Due**

Collect all outstanding fee records across the available categories:
- SASTRA Due
- Hostel Due
- SRC Due
- Chennai Campus Due


**Fee Due Details**

| Field       | Data collected                   |
| ----------- | -------------------------------- |
| Semester    | Semester associated with the fee |
| Fee Details | Fee category / description       |
| Due Date    | Payment deadline                 |
| Due Amount  | Outstanding amount               |


